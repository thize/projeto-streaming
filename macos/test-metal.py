"""Verify completion and frame accounting in the packaged player with generated media."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess as sp

root = Path(__file__).resolve().parents[1]
env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}

def check(codec, size, container="mpegts"):
    options = ["-tune","zerolatency","-preset","ultrafast"] if codec=="libx264" else ["-realtime","1"]
    cmd = ["ffmpeg","-nostdin","-loglevel","error","-re","-readrate_initial_burst","0.001","-f","lavfi",
           "-i",f"testsrc2=size={size}:rate=30","-frames:v","90","-c:v",codec,*options,
           "-pix_fmt","yuv420p","-g","30","-bf","0","-b:v","3M","-flush_packets","1","-muxdelay","0","-f",container,"pipe:1"]
    session = dict(env)
    if container=="matroska": session["STREAM_CONTAINER_MKV"]="1"
    with sp.Popen(cmd,stdout=sp.PIPE) as video:
        try:
            player = sp.run([exe],stdin=video.stdout,env=session,stderr=sp.PIPE,text=True,timeout=20)
            assert player.returncode==0,player.stderr[-500:]
            assert video.wait(timeout=5)==0
        finally:
            if video.poll() is None: video.terminate()
    fields = {k:int(v) for k,v in re.findall(r"(\w+)=(\d+)",player.stderr)}
    assert fields["decoded"]==90,fields
    assert fields["status"]==fields["gpuErrors"]==fields["unavailable"]==0,fields
    assert fields["completed"]==fields["submitted"]>=63,fields
    assert fields["superseded"]+fields["completed"]==90,fields
    print(json.dumps({"codec":codec,"size":size,"container":container,**fields}),flush=True)

parser=argparse.ArgumentParser()
parser.add_argument("--repeat",type=int,choices=range(1,11),default=1)
parser.add_argument("--bundle",type=Path,default=root/"target/Stream.app")
args=parser.parse_args()
exe=args.bundle/"Contents/MacOS/metal-player"
for _ in range(args.repeat):
    check("libx264","960x540")
    check("hevc_videotoolbox","540x960")
check("libx264","960x540","matroska")
bad = sp.run([exe],input=b"no video",env=env,stderr=sp.PIPE,timeout=10)
assert bad.returncode==1 and b"submitted=0" in bad.stderr,bad.stderr[-500:]
print("OK invalid video rejected")
