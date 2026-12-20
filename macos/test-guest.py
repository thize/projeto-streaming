"""Loopback guest rotation. Run --synthetic or explicitly request --capture.

Run separately from the iOS pairing tests. The CLI uses UDP 4343 and 4344.
Passwords travel only through inherited pipes.
"""
import argparse
import json
import os
from pathlib import Path
import queue
import secrets
import shutil
import subprocess as sp
import sys
import tempfile
import threading

root = Path(__file__).resolve().parents[1]


def exercise(exe):
    env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
    env.update(STREAM_RELIABLE="1", STREAM_UI_VIEW="1", STREAM_LIMIT="4",
               STREAM_FPS="30", STREAM_MAX_HEIGHT="720", STREAM_GUEST="temporary")
    addr = "127.0.0.1:4343"
    host = sp.Popen([exe,"available",addr],stdin=sp.PIPE,stdout=sp.PIPE,text=True,env=env)
    events = queue.Queue()

    def read():
        for line in host.stdout:
            events.put(line.strip())
        events.put("EOF")

    def wait(name):
        event = events.get(timeout=15)
        if event != name:
            raise RuntimeError(f"Expected {name}, got {event}")
        print(name,flush=True)

    def rotate():
        password = secrets.token_hex(10)
        host.stdin.write(password+"\n")
        host.stdin.flush()
        wait("guest")
        return password

    def connect(password,expected):
        result = sp.run([exe,"verify",addr],input="pw:"+password+"\n",
                        capture_output=True,text=True,timeout=20,env=env)
        if expected:
            if result.returncode:
                raise RuntimeError(result.stderr)
            wait("guest-active")
            stats = json.loads(result.stdout)
            assert stats["lost"] == 0 and stats["delivered"] > 0
            print(json.dumps(stats),flush=True)
            wait("guest")
            wait("expired")
        else:
            assert result.returncode != 0
            wait("guest-denied")
            wait("guest")

    try:
        threading.Thread(target=read,daemon=True).start()
        old = rotate()
        connect(secrets.token_hex(10),False)
        connect(old,True)
        new = rotate()
        connect(old,False)
        connect(new,True)
    finally:
        host.stdin.close()
        try:
            host.wait(timeout=4)
        except sp.TimeoutExpired:
            host.kill()
            host.wait()
        host.stdout.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--synthetic",action="store_true",help="Use generated video without screen access")
    mode.add_argument("--capture",action="store_true",help="Use the real screen on loopback without recording")
    args = parser.parse_args()
    release = root/"target/release/stream"
    if args.synthetic:
        sys.dont_write_bytecode = True
        sys.path.insert(0,str(root/"mobile/ios"))
        from synthetic_host import install_synthetic_source
        with tempfile.TemporaryDirectory(prefix="stream-guest-") as folder:
            path = Path(folder)
            shutil.copy2(release,path/"stream")
            install_synthetic_source(path)
            exercise(path/"stream")
        print("OK guest rotation and view-only synthetic video")
    else:
        exercise(release)
        print("OK guest rotation and view-only capture")
