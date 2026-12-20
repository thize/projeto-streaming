"""Catalog UI on the debug + androidTest APKs. All host messages are synthetic."""
import subprocess as sp
import time
from emulator_ui import find, package, serial, shell, tap, ui

adb = ["adb","-s",serial,"shell"]
phase = "cache/catalog-phase"

def set_phase(value):
    sp.run(adb+["run-as",package,"tee",phase],input=value.encode(),stdout=sp.DEVNULL,check=True)

def wait_phase(value):
    for _ in range(80):
        if fixture.poll() is not None:
            raise RuntimeError(fixture.stdout.read())
        if shell("run-as",package,"cat",phase).strip() == value:
            return
        time.sleep(.15)
    raise TimeoutError(value)

def reply(result):
    set_phase(result)
    wait_phase("shown")
    return ui()

def action(items, label):
    return next(n for n in items if n["content-desc"]==label)

shell("am","force-stop",package)
shell("run-as",package,"mkdir","-p","cache")
set_phase("starting")
fixture = sp.Popen(adb+["am","instrument","-w","-e","fixture","catalog",package+".test/local.stream.ResumeFixture"],
                   stdout=sp.PIPE,text=True)
try:
    wait_phase("ready")
    tap(find(ui(),"Aplicativos"))
    items = ui()
    find(items,"Este Mac não informa o estado dos aplicativos.")
    action(items,"Abrir Jogo")
    assert not any(n["content-desc"].startswith("Fechar ") for n in items)
    print("OK legacy catalog",flush=True)
    items = reply("state")
    action(items,"Abrir Notas")
    action(items,"Retomar Editor")
    assert [n["content-desc"] for n in items if n["content-desc"].startswith("Fechar ")] == ["Fechar Jogo"]
    tap(action(items,"Retomar Jogo"))
    items = ui()
    assert action(items,"Fechar Jogo")["enabled"] == "false"
    items = reply("denied")
    find(items,"Jogo · O Mac recusou o pedido.")
    print("OK running, ownership, pending, denied",flush=True)
    tap(action(items,"Fechar Jogo"))
    items = ui()
    assert any("Salve seu progresso" in n["text"] for n in items)
    tap(find(items,"Cancelar"))
    tap(action(ui(),"Fechar Jogo"))
    tap(find(ui(),"Pedir fechamento"))
    assert action(ui(),"Retomar Jogo")["enabled"] == "false"
    items = reply("closed")
    find(items,"Jogo · Aplicativo fechado.")
    action(items,"Abrir Jogo")
    assert not any(n["content-desc"].startswith("Fechar ") for n in items)
    tap(find(items,"Voltar"))
    set_phase("done")
    result = fixture.communicate(timeout=12)[0]
    assert "INSTRUMENTATION_CODE: -1" in result, result
    print("OK warning, cancel, confirm, closed, exact request count")
finally:
    shell("am","force-stop",package)
    if fixture.poll() is None:
        fixture.terminate()
        fixture.wait(timeout=5)
    shell("run-as",package,"rm","-f",phase)
