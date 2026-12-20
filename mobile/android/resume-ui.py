"""Run on an empty disposable emulator with both debug and androidTest APKs installed."""
import os
from pathlib import Path
import select
import shutil
import subprocess as sp
import tempfile
import time

from emulator_ui import find, package, serial, shell, tap, ui

root = Path(__file__).resolve().parents[2]
ip = "10.0.2.2"
resume = "Retomar · " + ip

def private(*args):
    return shell("run-as", package, *args)

def write(path, data):
    sp.run(["adb","-s",serial,"shell","run-as",package,"tee",path],
           input=data,stdout=sp.DEVNULL,check=True)

def launch():
    shell("am","start","-W","-n",package+"/local.stream.MainActivity")
    return ui()

def command(line):
    host.stdin.write((line+"\n").encode())
    host.stdin.flush()

def response(prefix):
    assert select.select([host.stdout],[],[],12)[0], "Host timeout"
    line = host.stdout.readline().strip()
    assert line.startswith(prefix), "Unexpected host state"
    return line[len(prefix):]

def serve():
    command("serve test demo")
    response(b"Paired ")

def background():
    shell("input","keyevent","KEYCODE_HOME")
    response(b"idle")
    time.sleep(1)
    return launch()

def no_offer(items):
    find(items,"Computadores")
    assert not any(n["text"].casefold()==resume.casefold() for n in items)

shell("am","force-stop",package)
private("mkdir","-p","shared_prefs","cache")
if any(f.startswith(("settings.xml","computers.xml","profiles.xml")) for f in private("ls","shared_prefs").split()):
    raise SystemExit("Requires an empty test emulator.")
with tempfile.TemporaryDirectory() as tmp:
    folder = Path(tmp)
    exe = folder/"stream-release"
    shutil.copy2(root/"target/release/stream",exe)
    vault = folder/"peer-vault"
    vault.write_text("""#!/bin/sh
set -euC
umask 077
test "$2" = host-test.bin
case "$1" in
    add) cat > "$HOME/$2" ;;
    read) cat "$HOME/$2" ;;
    *) exit 1 ;;
esac
""")
    vault.chmod(0o700)
    env = dict(HOME=tmp,PATH=os.environ["PATH"],STREAM_SECONDS="60",STREAM_RELIABLE="1",
               STREAM_ENCODER="libx264",STREAM_FPS="30",STREAM_UI_VIEW="1")
    host = sp.Popen([exe,"agent","127.0.0.1:4343"],env=env,stdin=sp.PIPE,stdout=sp.PIPE,bufsize=0)
    try:
        command("pair test view")
        write("cache/resume-test",response(b"pairing "))
        write("shared_prefs/settings.xml",b'<map><boolean name="sound" value="false"/></map>')
        result = shell("am","instrument","-w",package+".test/local.stream.ResumeFixture")
        assert "INSTRUMENTATION_CODE: -1" in result, result
        serve()
        tap(find(launch(),ip+" · Registrado"))
        find(ui(),"Pausar")
        items = background()
        serve()
        tap(find(items,resume))
        items = ui()
        find(items,"Pausar")
        tap(find(items,"Sair"))
        response(b"idle")
        no_offer(ui())
        serve()
        tap(find(ui(),ip+" · Registrado"))
        find(ui(),"Pausar")
        tap(find(background(),"Dispensar"))
        no_offer(ui())
        serve()
        tap(find(ui(),ip+" · Registrado"))
        find(ui(),"Pausar")
        command("revoke")
        response(b"revoked")
        time.sleep(2)
        no_offer(ui())
        print("OK saved session, background, manual resume, exit, dismissal, host termination")
    finally:
        host.terminate()
        host.wait(timeout=5)
        shell("am","force-stop",package)
        private("rm","-f","cache/resume-test","shared_prefs/settings.xml","shared_prefs/computers.xml")
