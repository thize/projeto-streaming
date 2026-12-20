"""Android debug APK + loopback-only demo-catalog. No real apps or screen capture."""
import os
from pathlib import Path
import re
import select
import subprocess as sp
import time

from emulator_ui import check_focus, failures, find, package, serial, shell, tap, ui

root = Path(__file__).resolve().parents[2]
exe = root / "target" / os.environ.get("PROFILE","debug") / "stream"
fixture = "cache/catalog-loopback"
address = "127.0.0.1:56821"

def private(*args):
    return shell("run-as",package,*args)

def expected(prefix):
    deadline = time.monotonic()+25
    while time.monotonic()<deadline:
        if not select.select([host.stdout],[],[],max(0,deadline-time.monotonic()))[0]:
            break
        line = host.stdout.readline().strip()
        if not line:
            break
        if line.startswith(prefix):
            return line
        if line.startswith(b"catalog "):
            raise AssertionError(f"Unexpected event before {prefix!r}")
    raise TimeoutError(f"Waiting for {prefix!r}")

def event(message):
    value = ("catalog "+message).encode()
    assert expected(value)==value
    print("Host:",message,flush=True)

def action(items,label):
    return next(n for n in items if n["content-desc"]==label)

def no_close(items,name):
    assert not any(n["content-desc"]=="Fechar "+name for n in items)

def session(supported=True):
    shell("am","force-stop",package)
    sp.run(["adb","-s",serial,"shell","run-as",package,"tee",fixture],
           input=token,stdout=sp.DEVNULL,check=True)
    shell("am","start","-W","-n",package+"/local.stream.MainActivity")
    if supported:
        event("ready")
    else:
        expected(b"connecting")
        time.sleep(1)
    items = ui()
    find(items,"Pausar")
    if not supported:
        assert find(items,"Biblioteca indisponível")["enabled"] == "false"
        assert not any(n["text"] == "Aplicativos" for n in items)
        return items
    tap(find(items,"Aplicativos"))
    items = ui()
    find(items,"O Mac precisa aprovar os pedidos.")
    action(items,"Retomar Puzzle.app")
    no_close(items,"Puzzle.app")
    return items

def leave(items,dialog=True):
    if dialog:
        tap(find(items,"Voltar"))
        items = ui()
    tap(find(items,"Sair"))
    items = ui()
    find(items,"Computadores")
    assert not any(n["text"].startswith("Retomar · ") for n in items)
    pid = shell("pidof",package).strip()
    for _ in range(40):
        logs=shell("logcat","-d","--pid="+pid,"-s","StreamAudio:I")
        video = re.findall(r"Video=H.264 frames=(\d+)",logs)
        if video:
            assert int(video[-1])>0
            print("H.264 frames:",video[-1],flush=True)
            break
        time.sleep(.2)
    else:
        raise RuntimeError("Missing decoder summary")

shell("am","force-stop",package)
# A cold boot can report completion before the launcher and SystemUI stabilize.
deadline = time.monotonic() + 45
last = None
while time.monotonic() < deadline:
    current = check_focus()
    if shell("getprop","sys.boot_completed").strip() == "1" and "Window{" in current:
        state = (current, shell("pidof","com.android.systemui").strip())
        if state == last:
            break
        last = state
    else:
        last = None
    time.sleep(1)
else:
    raise RuntimeError(f"Emulator not ready: {current}")
baseline = failures()
print(f"Emulator ready: {current}",flush=True)
private("mkdir","-p","cache","shared_prefs")
if {"loopback","catalog-loopback"}.intersection(private("ls","cache").split()):
    raise SystemExit("Test fixture already present.")
if any(n.startswith(("computers.xml","profiles.xml")) for n in private("ls","shared_prefs").split()):
    raise SystemExit("Use a disposable emulator without saved computers.")
env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
env.update(STREAM_SECONDS="90",STREAM_FPS="30",STREAM_RELIABLE="1",
           STREAM_DEMO_SESSIONS="2",STREAM_ENCODER="libx264")
host = sp.Popen([exe,"host","demo-catalog",address],env=env,stdout=sp.PIPE,bufsize=0)
try:
    expected(b"Host ")
    token = host.stdout.readline().strip()
    assert token.count(b".")==1
    items = session()
    no_close(items,"Demo.app")
    tap(action(items,"Abrir Demo.app"))
    event("opened 0")
    items = ui()
    find(items,"Demo.app · Aplicativo aberto.")
    action(items,"Fechar Demo.app")
    leave(items)
    items = session()
    tap(action(items,"Retomar Demo.app"))
    event("resumed 0")
    items = ui()
    find(items,"Demo.app · Aplicativo retomado.")
    tap(action(items,"Retomar Puzzle.app"))
    event("denied 1")
    items = ui()
    find(items,"Puzzle.app · O Mac recusou o pedido.")
    no_close(items,"Puzzle.app")
    tap(action(items,"Fechar Demo.app"))
    items = ui()
    assert any("Salve seu progresso" in n["text"] for n in items)
    tap(find(items,"Cancelar"))
    tap(action(ui(),"Fechar Demo.app"))
    tap(find(ui(),"Pedir fechamento"))
    event("closed 0")
    items = ui()
    find(items,"Demo.app · Aplicativo fechado.")
    no_close(items,"Demo.app")
    action(items,"Abrir Demo.app")
    leave(items)
    assert host.wait(timeout=12)==0
    assert not any(n.startswith(("computers.xml","profiles.xml")) for n in private("ls","shared_prefs").split())
    print("OK Android QUIC catalog across two sessions, cancellation, approval and refusal",flush=True)
    env.update(STREAM_UI_VIEW="1")
    host = sp.Popen([exe,"host","demo",address],env=env,stdout=sp.PIPE,bufsize=0)
    expected(b"Host ")
    token = host.stdout.readline().strip()
    assert token.count(b".")==1
    leave(session(supported=False),dialog=False)
    assert host.wait(timeout=12)==0
    print("OK unavailable catalog on non-desktop demo")
    problems = failures() - baseline
    if problems:
        raise RuntimeError(f"Stream ANR or crash during test: {sorted(problems)}")
    print("OK no Stream am_anr or am_crash events")
finally:
    shell("am","force-stop",package)
    private("rm","-f",fixture)
    if host.poll() is None:
        host.terminate()
    host.wait(timeout=5)
