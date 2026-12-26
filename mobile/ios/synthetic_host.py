"""Disposable local source for approval and guest access tests. No screen input."""
from pathlib import Path
import subprocess as sp
import time


# Lines that only describe a session in progress. The tests follow the others.
DETAILS = {"session-profile"}


def install_synthetic_source(folder: Path, *, chosen=False):
    """`chosen`: a registered device chooses the picture, so any frame rate may be asked for.
    Its video goes in datagrams, one slice per picture: two threads would cut each picture in two."""
    path = folder/"screen-host"
    path.write_text("""#!/bin/sh
set -eu
test "$1" = 0
test "$2" = 30
test "$STREAM_MAC_CODEC" = h264
exec ffmpeg -nostdin -v error -re -f lavfi -i testsrc2=size=640x360:rate=30 \\
    -t "$STREAM_LIMIT" -c:v libx264 -threads 2 -preset ultrafast -tune zerolatency \\
    -bf 0 -g 30 -pix_fmt yuv420p -f h264 pipe:1
""" if not chosen else """#!/bin/sh
set -eu
test "$1" = 0
exec ffmpeg -nostdin -v error -re -f lavfi -i testsrc2=size=640x360:rate=30 \\
    -t "$STREAM_LIMIT" -c:v libx264 -threads 1 -preset ultrafast -tune zerolatency \\
    -bf 0 -g 30 -pix_fmt yuv420p -f h264 pipe:1
""")
    path.chmod(0o700)


class VideoProbe:
    def __init__(self, device, bundle):
        root = sp.check_output(["xcrun","simctl","get_app_container",device,bundle,"data"],text=True).strip()
        self.folder=Path(root)/"Library/Caches"
        self.video=self.folder/"stream-test-video"
        self.metal=self.folder/"stream-test-metal"

    def reset(self):
        self.video.unlink(missing_ok=True)
        self.metal.unlink(missing_ok=True)

    def await_result(self):
        deadline=time.monotonic()+10
        while not self.video.exists() and time.monotonic()<deadline:
            time.sleep(.1)
        if not self.video.exists() or not self.metal.exists():
            raise RuntimeError("iOS did not finish the playback probe")

    def verify_denied(self):
        self.await_result()
        if self.video.read_text().split()[1] != "0" or self.metal.read_text().split()[:3] != ["0","0","0"]:
            raise RuntimeError("Denied session received video or submitted Metal work")
        print("OK denied session, zero video frames and Metal submissions",flush=True)
        self.reset()

    def verify(self, *, minimum=90):
        self.await_result()
        codec,frame_count=self.video.read_text().split()
        sent,completed,errors,_,_=map(int,self.metal.read_text().split())
        if codec!="H264" or int(frame_count)<minimum or not (sent>=completed>0) or errors:
            raise RuntimeError(f"Missing H.264 playback or Metal completion: {codec} {frame_count} decoded, {sent} sent, {completed} completed, {errors} errors")
        print("OK iOS",codec,frame_count,"decoded,",completed,"Metal completions",flush=True)
        self.reset()
