"""Exercise profiles on a disposable emulator with no registered devices."""
from emulator_ui import find, package, serial, shell, tap, ui
import subprocess as sp
import xml.etree.ElementTree as ET

def private(*args):
    return shell("run-as", package, *args)

def stop():
    shell("am","force-stop",package)

def start():
    shell("am","start","-W","-n",package+"/local.stream.MainActivity")
    return ui()

def profile(items, title):
    return next(n for n in items if n["content-desc"]=="Perfil de "+title)

def saved():
    return {n.attrib["name"]:n.attrib.get("value",n.text)
            for n in ET.fromstring(private("cat","shared_prefs/profiles.xml"))}

ip="192.0.2.25"
stop()
private("mkdir","-p","shared_prefs")
files=("shared_prefs/computers.xml","shared_prefs/profiles.xml")
if any(n.startswith(("computers.xml","profiles.xml")) for n in private("ls","shared_prefs").split()):
    raise SystemExit("Use an empty test emulator for the profile fixture.")
# Only the address is used. No actual credentials or network connections.
fixture=f'<map><string name="{ip}">fixture</string></map>'
try:
    sp.run(["adb","-s",serial,"shell","run-as",package,"tee",files[0]],
           input=fixture.encode(),stdout=sp.DEVNULL,check=True)
    tap(profile(start(),ip))
    items=ui()
    tap(find(items,"Computador favorito"))
    for i,label in enumerate(["Sem som","Touchpad"]):
        selectors=[n for n in ui() if n["class"].endswith("Spinner")]
        tap(selectors[i])
        tap(find(ui(),label))
    tap(next(n for n in ui() if n["class"].endswith("EditText")))
    shell("input","text","Estudio")
    shell("input","keyevent","KEYCODE_BACK")
    tap(find(ui(),"Salvar"))
    profile(ui(),"Estudio")
    stop()
    items=start()
    assert any(n["text"].startswith("★ Estudio") and ip in n["text"] for n in items)
    assert saved()=={"favorite":ip,"name/"+ip:"Estudio","sound/"+ip:"false","direct/"+ip:"false"}
    tap(profile(items,"Estudio"))
    items=ui()
    find(items,"Sem som")
    find(items,"Touchpad")
    tap(find(items,"Esquecer"))
    tap(find(ui(),"Esquecer"))
    assert not any(ip in n["text"] for n in ui())
    assert not saved()
    print("OK name, favorite, audio, pointer, persistence and removal")
finally:
    stop()
    private("rm","-f",*files)
