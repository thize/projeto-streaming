"""G08, fresh disposable AVD only. Pass emulator serial and an empty output directory."""
import csv
import json
import os
from pathlib import Path
import re
import select
import subprocess as sp
import sys
import time
import tempfile
import xml.etree.ElementTree as ET

from emulator_ui import check_focus, failures, find, package, serial, shell, tap, ui

root = Path(__file__).resolve().parents[2]
out = Path(sys.argv[2])
out.mkdir(parents=True, exist_ok=True)
if any(out.iterdir()):
    raise SystemExit("Use an empty output directory.")
remote = "/sdcard/Download/stream-android.csv"
save = "Salvar diagnóstico medido (CSV)"
discard = "Descartar medição"


def checkbox(items):
    return next(n for n in items if n["text"].startswith("Medir próxima sessão"))


def enter_invitation(data):
    dex = shell("mktemp","/data/local/tmp/stream-energy.XXXXXX").strip()
    assert re.fullmatch("/data/local/tmp/stream-energy[.][a-zA-Z0-9]+",dex)
    try:
        sp.run(["adb","-s",serial,"push",fixture,dex],check=True)
        shell("chmod","400",dex)
        sp.run(["adb","-s",serial,"shell","CLASSPATH="+dex,"app_process","/","EnergyInvite"],
               input=data,check=True,timeout=12)
    finally:
        shell("rm","-f",dex)


def connect(host):
    assert host.stdout.readline().startswith(b"Host 127.0.0.1:4343 / demo.")
    invitation = host.stdout.readline().strip()
    assert re.fullmatch(rb"[a-zA-Z0-9_-]+[.][a-zA-Z0-9_-]+", invitation)
    tap(find(ui(), "Adicionar por IP"))
    fields = [n for n in ui() if n["class"].endswith("EditText")]
    assert len(fields)==1
    tap(fields[0])
    shell("input","text","10.0.2.2")
    shell("input","keyevent","KEYCODE_BACK")
    tap(find(ui(),"Já tenho um convite"))
    items = ui()
    assert find(items, "Conectar")["enabled"]=="false"
    tap([n for n in items if n["class"].endswith("EditText")][1])
    time.sleep(.6)
    enter_invitation(data=invitation+b"\n")
    shell("input","keyevent","KEYCODE_BACK")
    tap(find(ui(), "Conectar"))
    assert select.select([host.stdout],[],[],30)[0] and host.stdout.readline().strip()==b"connecting"
    print("Connected to view-only synthetic demo")
    # The status is updated every second and may prevent UiAutomator from
    # reaching idle. Let the timed source finish, then inspect the saved CSV.
    if host.wait(timeout=80) != 0:
        raise RuntimeError("Timed demo failed")
    print("Timed demo finished")


def export():
    tap(find(ui(),save))
    deadline = time.monotonic()+30
    while "documentsui" not in check_focus().lower():
        if time.monotonic()>deadline:
            raise TimeoutError("Local Android file picker unavailable")
        time.sleep(.4)
    path=shell("mktemp","/data/local/tmp/stream-picker.XXXXXX").strip()
    assert re.fullmatch("/data/local/tmp/stream-picker[.][a-zA-Z0-9]+",path)
    try:
        shell("uiautomator","dump",path)
        xml=shell("cat",path)
    finally:
        shell("rm","-f",path)
    doc = ET.fromstring(xml[xml.index("<?xml"):xml.index("</hierarchy>")+12])
    items = [n.attrib for n in doc.iter("node") if n.get("package","").endswith(".documentsui")]
    assert any(n["text"] in ("Downloads","Download") for n in items)
    assert any(n["text"] in ("stream-android.csv","stream-android") for n in items)
    tap(next(n for n in items if n["text"].lower() in ("save","salvar") and n["enabled"]=="true"))
    find(ui(),discard)
    for _ in range(20):
        if remote.split("/")[-1] in shell("ls","/sdcard/Download").splitlines():
            if int(shell("stat","-c","%s",remote))>0:
                break
        time.sleep(.25)
    report = out/"session.csv"
    sp.run(["adb","-s",serial,"pull",remote,str(report)],check=True)
    rows = list(csv.DictReader(report.read_text().splitlines()))
    assert len(rows)>=3 and rows[0]["elapsed_s"]=="0.000"
    assert all(row["platform"]=="android" and row["profile"]=="auto" for row in rows)
    assert 30 <= float(rows[1]["elapsed_s"]) < 45 and int(rows[-1]["frames"]) > 0
    result = sp.run([sys.executable,"-B",root/"ferramentas/g08-field.py",report,
                     "--device","Android AVD","--scene","demo","--network","loopback"],
                    capture_output=True,text=True)
    assert result.returncode==1, result.stderr
    assert "shorter_than_8h" in result.stdout
    json.loads(result.stdout)
    (out/"analysis.json").write_text(result.stdout)
    print("Partial diagnostic accepted",len(rows),"samples",rows[-1]["frames"],"frames")
    tap(find(ui(),discard))
    tap(find(ui(),"Descartar"))
    items = ui()
    assert checkbox(items)["checked"]=="false"
    assert not any(n["text"] in (save,discard) for n in items)
    print("Discarded in-memory report and verified opt-in reset")


if __name__=="__main__":
    assert remote.split("/")[-1] not in shell("ls","/sdcard/Download").splitlines()
    if "shared_prefs" in shell("run-as",package,"ls").split():
        assert not shell("run-as",package,"ls","shared_prefs").strip(), "Fresh AVD required"
    sdk = Path(os.environ.get("ANDROID_HOME",Path.home()/"Library/Android/sdk"))
    java = Path(os.environ.get("JAVA_HOME","/Applications/Android Studio.app/Contents/jbr/Contents/Home"))
    jar = sdk/"platforms/android-36/android.jar"
    tmp = tempfile.TemporaryDirectory()
    fixture = Path(tmp.name)/"classes.dex"
    sp.run([java/"bin/javac","--release","17","-cp",jar,"-d",tmp.name,
            Path(__file__).with_name("EnergyInvite.java")],check=True)
    sp.run([sdk/"build-tools/36.0.0/d8","--min-api","26","--lib",jar,"EnergyInvite.class"],
           env=dict(os.environ,JAVA_HOME=str(java)),cwd=tmp.name,check=True)
    before = failures()
    shell("am","force-stop",package)
    shell("am","start","-W","-n",package+"/local.stream.MainActivity")
    option = checkbox(ui())
    assert option["checked"]=="false"
    tap(option)
    assert checkbox(ui())["checked"]=="true"
    print("Opted in for one session")
    env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
    env.update(STREAM_SECONDS="42",STREAM_ENCODER="libx264",STREAM_FPS="30",
               STREAM_UI_VIEW="1",STREAM_RELIABLE="1")
    host = sp.Popen([root/"target/release/stream","host","demo","127.0.0.1:4343"],
                    stdout=sp.PIPE,env=env,bufsize=0)
    try:
        connect(host)
    finally:
        if host.poll() is None:
            host.terminate()
        host.wait(timeout=5)
    export()
    assert not failures()-before
