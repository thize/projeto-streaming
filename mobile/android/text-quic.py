"""Run with an installed debug APK on a disposable AVD. No clipboard or screenshots."""
from base64 import b64encode
import os
from pathlib import Path
import re
import select
import subprocess as sp
import time

from emulator_ui import check_focus, failures, find, package, serial, shell, tap, ui

root = Path(__file__).resolve().parents[2]
exe = root/"target/debug/stream"
fixture = "cache/text-loopback"
address = "127.0.0.1:56822"
disable = "Desativar troca neste aparelho até reconectar"
send = "Enviar ao computador"


def private(*args):
    return shell("run-as", package, *args)


def expected(prefix):
    deadline = time.monotonic()+30
    while time.monotonic() < deadline:
        if not select.select([host.stdout], [], [], max(0, deadline-time.monotonic()))[0]:
            break
        line = host.stdout.readline().strip()
        if not line:
            break
        if line.startswith(prefix):
            return line
        if line.startswith((b"extras ", b"extra ")):
            raise AssertionError("Unexpected text channel event")
    raise TimeoutError("Missing synthetic host event")


def deliver(value):
    payload = b64encode(value.encode())
    host.stdin.write(nonce+b" 1 "+payload+b"\n")
    host.stdin.flush()
    time.sleep(.4)


def absent(items, *labels):
    hidden = {label.casefold() for label in labels}
    return all(n["text"].casefold() not in hidden for n in items)


def wait_for(label):
    for _ in range(4):
        items = ui()
        if not absent(items,label):
            return items
    raise AssertionError("Missing UI element: "+label)


def press(label):
    # Deliberately exclude both Android's and Stream's clipboard actions.
    assert label in ("Texto","Ver texto","Revisar novo texto","Descartar recebido",
                     send, disable, "Fechar","Sair")
    items = ui()
    for _ in range(3):
        button = next((n for n in items if n["text"].casefold()==label.casefold()),None)
        if button:
            assert button["enabled"]=="true" and package in check_focus()
            tap(button)
            return
        panel = next(n for n in items if n["scrollable"]=="true" and n["class"].endswith("ScrollView"))
        left,top,right,bottom = map(int,re.findall(r"\d+",panel["bounds"]))
        x = str((left+right)//2)
        shell("input","swipe",x,str(bottom-40),x,str(top+40),"300")
        items = ui()
    raise AssertionError("Missing control: "+label)


def type_draft(value):
    field = next(n for n in ui() if n["class"].endswith("EditText"))
    tap(field)
    # Wait for the editor to own the input connection before injecting the first key.
    for _ in range(4):
        state = ui()
        if any(n["class"].endswith("EditText") and n["focused"]=="true" for n in state):
            break
    else:
        raise AssertionError("The draft editor did not get focus")
    shell("input","text",value)
    items = ui()
    field = next(n for n in items if n["class"].endswith("EditText"))
    assert field["text"] == value, ("Draft did not match", len(field["text"]), len(value))
    print("OK draft length", len(value), flush=True)
    if "mInputShown=true" in shell("dumpsys","input_method"):
        shell("input","keyevent","KEYCODE_BACK")
    items = wait_for(f"{len(value.encode())} de 16.384 bytes")
    assert find(items,send)["enabled"]=="true"


shell("am","force-stop",package)
private("mkdir","-p","cache","shared_prefs")
if {"text-loopback","catalog-loopback","loopback"}.intersection(private("ls","cache").split()):
    raise SystemExit("An existing debug fixture must not be overwritten.")
if any(n.startswith(("computers.xml","profiles.xml")) for n in private("ls","shared_prefs").split()):
    raise SystemExit("Use an emulator without registered computers.")
baseline = failures()
env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
env.update(STREAM_SECONDS="300", STREAM_FPS="15", STREAM_RELIABLE="1", STREAM_ENCODER="libx264")
host = sp.Popen([exe,"host","demo-text",address], env=env, stdin=sp.PIPE, stdout=sp.PIPE, bufsize=0)
try:
    expected(b"Host 127.0.0.1:56822 / demo-text")
    token = host.stdout.readline().strip()
    assert re.fullmatch(rb"[A-Za-z0-9_-]+[.][A-Za-z0-9_-]{43}",token)
    sp.run(["adb","-s",serial,"shell","run-as",package,"tee",fixture],
           input=token,stdout=sp.DEVNULL,check=True)
    shell("am","start","-W","-n",package+"/local.stream.MainActivity")
    nonce = expected(b"extras 1 ").split()[-1]
    assert nonce.isdigit()
    assert "text-loopback" not in private("ls","cache").split()
    print("OK one-shot text-only EXT1 session",flush=True)

    first, second = "mensagemInicial", "mensagemNova"
    deliver(first)
    wait_for("Ver texto")
    press("Ver texto")
    items = wait_for(first)
    assert find(items,send)["enabled"]=="false"
    deliver(second)
    items = wait_for("Revisar novo texto")
    assert absent(items,first,second,"Copiar para este aparelho","Descartar recebido")
    press("Revisar novo texto")
    wait_for(second)
    press("Descartar recebido")
    assert absent(ui(),first,second,"Copiar para este aparelho","Descartar recebido")
    print("OK receive, invalidate stale preview, review and discard",flush=True)

    type_draft("rascunho")
    press("Fechar")
    press("Texto")
    items = ui()
    assert absent(items,"rascunho") and find(items,send)["enabled"]=="false"
    outgoing = "android119"
    type_draft(outgoing)
    press(send)
    assert expected(b"extra 1 ") == b"extra 1 "+b64encode(outgoing.encode())
    print("OK draft cleared on close and explicit send reached host",flush=True)

    press("Texto")
    press(disable)
    deliver("aposDesativar")
    items = ui()
    find(items,"Pausar")
    assert absent(items,"Texto","Ver texto","Trocar texto","aposDesativar")
    press("Sair")
    wait_for("Computadores")
    assert host.wait(timeout=15)==0
    assert not any(line.startswith(b"extra ") for line in host.stdout)
    assert not failures()-baseline
    assert not any(n.startswith(("computers.xml","profiles.xml")) for n in private("ls","shared_prefs").split())
    print("OK local revocation, exit, no saved registration, no app ANR or crash",flush=True)
finally:
    if host.poll() is None:
        host.terminate()
    host.wait(timeout=5)
    shell("am","force-stop",package)
    private("rm","-f",fixture)
