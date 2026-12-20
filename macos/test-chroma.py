"""Probe actual decoder planes using one synthetic H.264 scene. No screen access."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess as sp
import tempfile

root = Path(__file__).resolve().parents[1]
args = argparse.ArgumentParser(description=__doc__)
args.add_argument("--bundle", type=Path, default=root/"target/Stream.app")
args.add_argument("--repeat", type=int, default=2, choices=range(1,11))
options = args.parse_args()
exe = options.bundle/"Contents/MacOS/metal-player"
env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
env["STREAM_VIDEO_FORMATS"]="1"
report = dict(player=hashlib.sha256(exe.read_bytes()).hexdigest(), trials=[],
              scope="CPU libx264, H.264 MPEG-TS, VideoToolbox to Metal. No panel measurement or desktop capture.")


def run(*cmd, **kw):
    return sp.run(cmd, env=env, check=True, timeout=30, **kw)


def trial(path, fmt, expected):
    # RGB source keeps the full chroma detail until the requested conversion.
    run("ffmpeg","-nostdin","-v","error","-f","lavfi","-i","testsrc=size=640x360:rate=30",
        "-frames:v","90","-c:v","libx264","-threads","2","-pix_fmt",fmt,
        "-preset","ultrafast","-tune","zerolatency","-bf","0","-g","30","-crf","16",
        "-muxdelay","0","-f","mpegts",path)
    info=json.loads(run("ffprobe","-v","error","-select_streams","v:0","-show_entries",
                        "stream=pix_fmt,codec_name,profile","-of","json",path,stdout=sp.PIPE).stdout)["streams"][0]
    if info["pix_fmt"] != fmt or info["codec_name"] != "h264":
        raise RuntimeError(info)
    for _ in range(options.repeat):
        with sp.Popen(["ffmpeg","-nostdin","-v","error","-re","-readrate_initial_burst","0.001",
                       "-i",str(path),"-c","copy","-muxdelay","0","-flush_packets","1",
                       "-f","mpegts","pipe:1"], stdout=sp.PIPE, env=env) as stream:
            try:
                player=run(exe,stdin=stream.stdout,stderr=sp.PIPE,text=True)
                if stream.wait(timeout=5) != 0:
                    raise RuntimeError("remux failed")
            finally:
                if stream.poll() is None: stream.terminate()
        planes=re.findall(r"Metal surface=([0-9a-f]+) size=(\d+x\d+) chroma=(\d+x\d+)",player.stderr)
        stats={k:int(v) for k,v in re.findall(r"(\w+)=(\d+)",player.stderr.split("VideoToolbox decoded=")[-1])}
        if len(planes)!=1 or planes[0][1:]!=("640x360",expected):
            raise RuntimeError((fmt,planes))
        if not ("VideoToolbox decoded=90 " in player.stderr and stats["completed"]==stats["submitted"]>0
                and stats["completed"]+stats["superseded"]==90 and stats["gpuErrors"]==stats["unavailable"]==stats["status"]==0):
            raise RuntimeError(player.stderr[-500:])
        report["trials"].append(dict(**info,decoded=90,**stats,chroma=expected,
                                    fourcc=bytes.fromhex(planes[0][0]).decode("ascii",errors="replace"),
                                    encoded_bytes=path.stat().st_size))


with tempfile.TemporaryDirectory() as temp:
    for fmt,size in (("yuv420p","320x180"),("yuv444p","640x360")):
        trial(Path(temp)/(fmt+".ts"),fmt,size)
print(json.dumps(report,indent=2))
