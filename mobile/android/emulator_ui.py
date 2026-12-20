"""UI helpers for a disposable local Android emulator."""
import re
import subprocess as sp
import sys
import time
import xml.etree.ElementTree as ET

from test_lock import reserve
reservation = reserve()
serial=sys.argv[1]
assert re.fullmatch(r"emulator-\d+",serial)
package="local.stream.mobile"

def shell(*args):
    return sp.check_output(["adb","-s",serial,"shell",*args],text=True,timeout=20)

def focus():
    windows = shell("dumpsys","window","displays")
    return next((line.strip() for line in windows.splitlines() if "mCurrentFocus=" in line), "focus unknown")

def check_focus():
    current = focus()
    if "Application Not Responding" in current or "Application Error" in current:
        raise RuntimeError(f"Android system dialog: {current}")
    return current

def failures():
    # Keep only app events, never the full system log or UI hierarchy.
    events = shell("logcat","-b","events","-d","-s","am_anr:I","am_crash:I")
    return {line for line in events.splitlines() if f",{package}," in line}

def ui():
    pid = shell("pidof",package).strip()
    for attempt in range(5):
        path=shell("mktemp","/data/local/tmp/stream-test.XXXXXX").strip()
        assert re.fullmatch("/data/local/tmp/stream-test[.][a-zA-Z0-9]+",path)
        try:
            try:
                shell("uiautomator","dump",path)
                xml=shell("cat",path)
            except sp.CalledProcessError as exc:
                # API 37's UiAutomation process can exit 137 while refreshing
                # accessibility nodes. Retry the read only, never a user action.
                if exc.returncode != 137 or "uiautomator" not in exc.cmd or attempt == 4:
                    raise
                current = check_focus()
                if package not in current or shell("pidof",package).strip() != pid:
                    raise
                print(f"UiAutomator exit 137, retrying read. App pid={pid}, {current}", file=sys.stderr)
                xml = ""
        finally:
            shell("rm","-f",path)
        if "</hierarchy>" in xml:
            nodes=ET.fromstring(xml[:xml.index("</hierarchy>")+12]).iter("node")
            items=[n.attrib for n in nodes if n.get("package")==package]
            if items:
                if shell("pidof",package).strip() != pid:
                    raise RuntimeError("Stream restarted during UI inspection")
                return items
        current = check_focus()
        time.sleep(.5)
    raise RuntimeError(f"Stream did not reach the foreground. App pid={pid}, {current}")

def find(items,label):
    return next(n for n in items if n["text"].casefold()==label.casefold())

def tap(item):
    x,y,r,b=map(int,re.findall(r"\d+",item["bounds"]))
    shell("input","tap",str((x+r)//2),str((y+b)//2))

assert shell("getprop","ro.kernel.qemu").strip()=="1"
