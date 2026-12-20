"""Fail closed when an application is unavailable. No captured content is stored."""
from pathlib import Path
import os, json, subprocess as sp, sys
if sys.argv[1:] != ["--capture"]:
    raise SystemExit("Open Stream.app first and pass --capture")
root=Path(__file__).resolve().parents[1]
exe=root/"target/Stream.app/Contents/MacOS/screen-host"
app=Path.home()/"Applications/Stream.app/Contents/MacOS/StreamClient"
pids=[line.strip().split(maxsplit=1)[0] for line in sp.check_output(["ps","-axo","pid=,comm="],text=True).splitlines() if line.endswith(" "+str(app))]
assert len(pids)==1
env={k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
env.update(STREAM_MAX_HEIGHT="720",STREAM_LIMIT="3")
def capture(**options):
    with sp.Popen([exe,"0","30","4000"],env={**env,**options},stdout=sp.PIPE,stderr=None) as host:
        try:
            probe=sp.run(["ffprobe","-v","error","-f","h264","-count_frames","-show_entries","stream=nb_read_frames","-of","json","pipe:0"],stdin=host.stdout,stdout=sp.PIPE,timeout=12)
            status=host.wait(timeout=4)
            streams=json.loads(probe.stdout or b"{}").get("streams",[])
            return status,int(streams[0].get("nb_read_frames",0)) if streams else 0
        finally:
            if host.poll() is None: host.kill()
code,n=capture(STREAM_MAC_APP=pids[0],STREAM_LOOPBACK="1")
assert code==0 and n>0, (code,n)
print("Filtered app stream",n,"frames")
for values in [dict(STREAM_MAC_APP="missing"),dict(STREAM_MAC_DISPLAY="missing")]:
    code,n=capture(**values)
    assert code==1 and n==0
print("OK invalid selections did not produce frames")
