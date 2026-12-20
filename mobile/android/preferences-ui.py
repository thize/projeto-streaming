"""Exercise STREAM1 without pairing on a disposable emulator."""
import subprocess
import xml.etree.ElementTree as ET
from emulator_ui import shell, package, serial, find, tap, ui

def private(*args):
    return shell("run-as", package, *args)

def stop():
    shell("am", "force-stop", package)

def restart(expected):
    stop()
    shell("am", "start", "-W", "-n", package + "/local.stream.MainActivity")
    tap(find(ui(), "Ajustes entre aparelhos"))
    items = ui()
    find(items, expected)
    return items

def apply(items, code):
    tap(next(n for n in items if n["class"].endswith("EditText")))
    shell("input", "text", code)
    shell("input", "keyevent", "KEYCODE_BACK")
    tap(find(ui(), "Aplicar"))
    find(ui(), "Ordenar controles")

def permissions():
    return {line.strip().split(",")[0] for line in shell("dumpsys", "package", package).splitlines()
            if "android.permission." in line and "granted=" in line}

def saved():
    return {n.attrib["name"]: n.attrib.get("value", n.text)
            for n in ET.fromstring(private("cat", settings))}

stop()
private("mkdir", "-p", "shared_prefs")
files = private("ls", "shared_prefs").split()
if any(name.startswith(("computers.xml", "profiles.xml", "settings.xml.", "settings-j06")) for name in files):
    raise SystemExit("Use a disposable emulator without paired computers or pending backups.")
settings = "shared_prefs/settings.xml"
backup = "shared_prefs/settings-j06"
if "settings.xml" in files:
    private("mv", settings, backup)
try:
    fixture = b'<map><boolean name="economy" value="true"/><boolean name="lowLatency" value="false"/></map>'
    subprocess.run(["adb", "-s", serial, "shell", "run-as", package, "tee", settings],
                   input=fixture, check=True, stdout=subprocess.DEVNULL)
    before = permissions()
    assert before
    code = "STREAM1-01-4103256"
    apply(restart("STREAM1-11-0123456"), code)
    items = restart(code)
    expected = dict(sound="false", direct="true", order="4103256", economy="true", lowLatency="false")
    assert saved() == expected
    apply(items, "STREAM1-10-0000000")
    restart(code)
    assert saved() == expected
    assert not any(name.startswith(("computers.xml", "profiles.xml"))
                   for name in private("ls", "shared_prefs").split())
    assert permissions() == before
    print("OK STREAM1 import, restart, invalid code, isolated settings")
finally:
    stop()
    private("rm", "-f", settings, settings + ".bak")
    if "settings.xml" in files:
        private("mv", backup, settings)
