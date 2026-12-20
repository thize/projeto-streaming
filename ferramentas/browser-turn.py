"""Playwright regression against the existing isolated loopback TURN lab."""
import os
import subprocess
import sys
from m7_lab import Lab

engine = sys.argv[1] if len(sys.argv) > 1 else "webkit"
lab = Lab(0, 0)
# Firefox may bind to the Mac's own primary address even for a TURN
# destination of 127.0.0.1. Only permit replies to local host routes.
if engine == "firefox" and sys.platform == "darwin":
    import ipaddress
    for line in subprocess.check_output(["/sbin/ifconfig", "-a"], text=True).splitlines():
        fields = line.split()
        if fields[:1] != ["inet"]:
            continue
        ip = str(ipaddress.IPv4Address(fields[1]))
        route = subprocess.run(["/sbin/route", "-n", "get", ip], capture_output=True, text=True)
        if route.returncode == 0 and any("LOCAL" in line.split("<")[-1].split(">")[0].split(",") for line in route.stdout.splitlines() if "flags:" in line):
            lab.local_sources.add(ip)
env = {k: v for k, v in os.environ.items() if not k.startswith("STREAM_")}
env.update(STREAM_TURN=f"turn:127.0.0.1:{lab.port}?transport=udp",
           STREAM_TURN_USER="lab", STREAM_TURN_PASSWORD=lab.auth.decode(), STREAM_RELAY_ONLY="1")
with subprocess.Popen(["node", "browser-test.mjs", engine], cwd="web", env=env) as process:
    try:
        lab.pump(process, seconds=120)
    finally:
        print("TURN", dict(lab.stats), "allocations", len(lab.alloc), "channels", len(lab.channels))
    # Firefox uses TURN Send and Data indications without ChannelBind.
    assert lab.channels or lab.stats["method_22"] > 0
    assert len(lab.permissions) >= 2 and lab.stats["datagrams"] > 0
