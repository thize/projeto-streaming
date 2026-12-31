"""Test the hardware encoder and budget socket without starting ScreenCaptureKit."""
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile

root = Path(__file__).resolve().parents[1]
env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
with tempfile.TemporaryDirectory(prefix="stream-encoder-") as folder:
    exe = Path(folder)/"encoder-test"
    sp.run(["swiftc","-O","-D","STREAM_ENCODER_TEST",root/"macos/Capture.swift",
            root/"macos/EncoderTest.swift","-o",exe],check=True)
    for codec in ["h264","hevc"]:
        encoded = sp.run([exe],env=dict(env,STREAM_MAC_CODEC=codec),stdin=sp.DEVNULL,
                         capture_output=True,timeout=30)
        log = encoded.stderr.decode(errors="replace")
        if encoded.returncode:
            raise RuntimeError(log)
        def values(prefix):
            return [int(line[len(prefix):]) for line in log.splitlines() if line.startswith(prefix)]
        accepted = values("video_kbps=")
        readback = values("readback_bps=")
        if accepted != [6400,7200,8000] or readback != [8000000,8000000,6400000,6400000,7200000,8000000]:
            raise RuntimeError(log)
        info = sp.run(["ffprobe","-v","error","-f",codec,"-count_frames","-show_entries",
                       "stream=width,height,codec_name,nb_read_frames","-of","json","pipe:0"],
                      input=encoded.stdout,capture_output=True,timeout=15,check=True)
        stream, = json.loads(info.stdout)["streams"]
        # 75 moving frames plus the keyframe requested while the picture is still.
        if info.stderr or stream != dict(width=640,height=360,codec_name=codec,nb_read_frames="76"):
            raise RuntimeError((stream,info.stderr))
        print(json.dumps(dict(**stream,accepted_kbps=accepted,rejected_kbps=9000,
                              readback_bps=readback,frames_source="synthetic NV12")),flush=True)
