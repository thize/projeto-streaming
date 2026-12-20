"""Run against a disposable emulator with the debug and androidTest APKs installed."""
import os
from pathlib import Path
import re
import select
import subprocess as sp
import time

from emulator_ui import find, package, serial, shell, tap, ui

root = Path(__file__).resolve().parents[2]
adb = ["adb", "-s", serial, "shell"]
phase = "cache/input-phase"

def private(*args):
    return shell("run-as", package, *args)

def write(path, data):
    sp.run(adb + ["run-as", package, "tee", path], input=data, stdout=sp.DEVNULL, check=True)

def wait_phase(expected):
    deadline = time.monotonic() + 16
    while time.monotonic() < deadline:
        if fixture.poll() is not None:
            raise RuntimeError(fixture.stdout.read())
        current = private("cat", phase).strip()
        if current == expected:
            print(expected, flush=True)
            return
        time.sleep(.12)
    raise TimeoutError(f"Expected {expected}, got {current}")

def chord():
    shell("input", "keycombination", "-t", "1800", "KEYCODE_W", "KEYCODE_D")

shell("am", "force-stop", package)
private("mkdir", "-p", "cache")
if {"loopback", "input-phase"}.intersection(private("ls", "cache").split()):
    raise SystemExit("Fixture files already present.")
env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
env.update(STREAM_SECONDS="70", STREAM_ENCODER="libx264", STREAM_FPS="30",
           STREAM_UI_VIEW="1", STREAM_RELIABLE="1")
host = sp.Popen([root/"target/release/stream", "host", "demo", "127.0.0.1:4343"],
                stdout=sp.PIPE, env=env, bufsize=0)
fixture = None
try:
    assert host.stdout.readline().startswith(b"Host ")
    token = host.stdout.readline().strip()
    assert b"." in token
    write("cache/loopback", token)
    write(phase, b"starting")
    fixture = sp.Popen(adb + ["am", "instrument", "-w", "-e", "fixture", "input", package+".test/local.stream.ResumeFixture"],
                       stdout=sp.PIPE, text=True)
    assert select.select([host.stdout], [], [], 25)[0] and host.stdout.readline().strip()==b"connecting"
    wait_phase("ready")
    items = ui()
    find(items, "Pausar")
    x1,y1,x2,y2 = map(int, re.findall(r"\d+", find(items, "E")["bounds"]))
    point = [str((x1+x2)//2), str((y1+y2)//2)]
    shell("input", "motionevent", "DOWN", *point)
    try:
        chord()
        wait_phase("cleared")
    finally:
        shell("input", "motionevent", "UP", *point)
    write(phase, b"released")
    wait_phase("restored")
    chord()
    wait_phase("paused")
    items = ui()
    find(items, "Pausa neste aparelho")
    tap(find(items, "Retomar sessão"))
    wait_phase("resumed")
    items = ui()
    find(items, "Pausar")
    assert host.poll() is None
    tap(find(items, "Sair"))
    result = fixture.communicate(timeout=15)[0]
    assert "INSTRUMENTATION_CODE: -1" in result, result
    assert host.wait(timeout=10) == 0
    print("OK touchpad 1,0,2,0,0m,0,1,1m,0; local E+W+D, focus release, W+D, pause, resume, exit. Demo ignores remote commands.")
finally:
    shell("am", "force-stop", package)
    if fixture is not None and fixture.poll() is None:
        fixture.terminate()
        fixture.wait(timeout=5)
    if host.poll() is None:
        host.terminate()
    host.wait(timeout=5)
    private("rm", "-f", phase, "cache/loopback")
