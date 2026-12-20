"""Exercise the local pause in a real emulator session, with silent audio."""
import sys
import os
from pathlib import Path
import re
import select
import subprocess as sp
import time

from emulator_ui import find, package, serial, shell, tap, ui

root = Path(__file__).resolve().parents[2]
out = root / "runs/mobile"
out.mkdir(parents=True, exist_ok=True)
env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
unplug = "--unplug" in sys.argv
env.update(STREAM_SECONDS="32", STREAM_ENCODER="libx264", STREAM_FPS="30",
           STREAM_UI_VIEW="1", STREAM_RELIABLE="1")
shell("am","force-stop",package)
host = sp.Popen([root/"target/release/stream","host","demo","127.0.0.1:4343"],
                stdout=sp.PIPE,env=env)
try:
    assert host.stdout.readline().startswith(b"Host ")
    token = host.stdout.readline().strip()
    assert b"." in token
    shell("run-as",package,"mkdir","-p","cache")
    sp.run(["adb","-s",serial,"shell","run-as",package,"tee","cache/loopback"],
           input=token,stdout=sp.DEVNULL,check=True)
    shell("am","start","-W","-n",package+"/local.stream.MainActivity","--ez","unplug",str(unplug).lower())
    assert select.select([host.stdout],[],[],25)[0] and host.stdout.readline().strip()==b"connecting"
    pid = shell("pidof",package).strip()
    assert pid.isdigit()
    time.sleep(2)
    tap(find(ui(),"Pausar"))
    paused=ui()
    find(paused,"Pausa neste aparelho")
    find(paused,"Sair")
    assert not any(n["text"]=="Pausar" for n in paused)
    with (out/"android-paused.png").open("wb") as photo:
        sp.run(["adb","-s",serial,"exec-out","screencap","-p"],stdout=photo,check=True)
    tap(find(paused,"Retomar sessão"))
    resumed=ui()
    find(resumed,"Pausar")
    if unplug:
        tap(find(resumed,"Retomar áudio"))
        resumed=ui()
        find(resumed,"Pausar")
    assert not any(n["text"]=="Retomar áudio" for n in resumed)
    assert shell("pidof",package).strip()==pid and host.poll() is None
    assert host.wait(timeout=40)==0
    for _ in range(50):
        logs=shell("logcat","-d","--pid="+pid,"-s","StreamAudio:I")
        if "Received PCM=" in logs: break
        time.sleep(.1)
    hidden,muted,after=map(int,re.findall(r"Hidden video=(\d+) pausedPCM=(\d+) resumedPCM=(\d+)",logs)[-1])
    sent=int(re.findall(r"Video=H.264 frames=(\d+)",logs)[-1])
    audio=int(re.findall(r"Oboe frames=(\d+)",logs)[-1])
    pcm=int(re.findall(r"Received PCM=(\d+)",logs)[-1])
    print("Video rendered, hidden",sent,hidden,"PCM decoded, accepted, muted, resumed",pcm,audio,muted,after)
    assert after>=48000*4
    assert hidden>=30 and sent>=300 and sent+hidden>=865
    assert pcm==32*48000 and muted>=48000 and .87*(pcm-muted)<audio<=pcm-muted
finally:
    if host.poll() is None: host.terminate()
    host.wait(timeout=5)
