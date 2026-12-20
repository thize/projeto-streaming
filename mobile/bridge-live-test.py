"""Run six synthetic loopback sessions against the release C ABI on macOS."""
import hashlib
import os
from pathlib import Path
import platform
import re
import select
import subprocess as sp
import tempfile

ROOT = Path(__file__).resolve().parents[1]
HOST = ROOT/"target/release/stream"
LIB = ROOT/"target/release/libstream_mobile.a"


def read(pipe, timeout):
    if not select.select([pipe], [], [], timeout)[0]:
        raise TimeoutError("bridge test timeout")
    data = pipe.readline(8192)
    if not data.endswith(b"\n"):
        raise RuntimeError("incomplete test protocol")
    return data


def run(exe):
    env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
    env.update(STREAM_RELIABLE="1", STREAM_SECONDS="2", UBSAN_OPTIONS="halt_on_error=1")
    runner = sp.Popen([exe],stdin=sp.PIPE,stdout=sp.PIPE,bufsize=0,env=env)
    try:
        for mode in ("pre","handshake","role","frame","blocked","normal"):
            host = sp.Popen([HOST,"host","demo","127.0.0.1:0"],stdout=sp.PIPE,bufsize=0,
                            stderr=sp.DEVNULL,stdin=sp.DEVNULL,env=env)
            try:
                bound = re.match(rb"Host (127\.0\.0\.1:(\d+)) / demo",read(host.stdout,6))
                if not bound or int(bound[2])<=4344:
                    raise RuntimeError("unexpected demo endpoint")
                invite = read(host.stdout,6)
                runner.stdin.write(bound[1]+b"\n"+invite)
                summary = read(runner.stdout,12)
                if not summary.startswith(mode.encode()+b" callbacks="):
                    raise RuntimeError("wrong trial order")
                print(summary.decode().strip(),flush=True)
                if mode=="normal" and host.wait(timeout=6)!=0:
                    raise RuntimeError("normal session failed")
            finally:
                if host.poll() is None:
                    host.terminate()
                host.wait(timeout=6)
                host.stdout.close()
        summary = read(runner.stdout,5)
        if not summary.startswith(b"OK C ABI ") or runner.wait(timeout=5)!=0:
            raise RuntimeError("lifetime assertion failed")
        print(summary.decode().strip())
    finally:
        if runner.poll() is None:
            runner.kill()
        runner.wait()
        runner.stdin.close()
        runner.stdout.close()


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as folder:
        exe = Path(folder)/"bridge-live"
        for path in (LIB,HOST):
            print(path.name,hashlib.sha256(path.read_bytes()).hexdigest(),flush=True)
        opus = sp.check_output(["pkg-config","--libs","opus"],text=True).split()
        sp.run(["clang","-std=c11","-Wall","-Wextra","-Werror","-fsanitize=address,undefined",
                "-fno-omit-frame-pointer","-mmacosx-version-min="+platform.mac_ver()[0],
                ROOT/"mobile/bridge-live-test.c",LIB,"-framework","Security",
                "-framework","CoreFoundation","-framework","SystemConfiguration",
                *opus,"-o",exe],check=True)
        run(exe)
