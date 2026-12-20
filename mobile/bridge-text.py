"""macOS release ABI and synthetic loopback demo. No system Keychain or clipboard."""
import argparse
import base64
import collections
import ctypes as c
import hashlib
import json
import os
from pathlib import Path
import queue
import re
import runpy
import subprocess as sp
import tempfile
import threading

bridge = runpy.run_path(str(Path(__file__).with_name("bridge-termination.py")))
EVENT = bridge["EVENT"]
LIMIT = 16384
BOUNDARY = "🚀".encode()*4096


def check(ok, why):
    if not ok:
        raise RuntimeError(why)


def limits(abi):
    invalid = [None, b"", b"x\0y", b"\xff", b"\xf0\x9f", b"\xc0\x80", BOUNDARY+b"!"]
    valid = [b"x", "Olá\n🌐".encode(), BOUNDARY]
    handle = abi.stream_new()
    try:
        for payload in invalid:
            check(abi.stream_text(handle,payload,1 if payload is None else len(payload))==0,
                  "invalid buffer accepted")
        check(abi.stream_text(handle,b"x",-1)==0, "negative length accepted")
        for payload in valid:
            check(abi.stream_text(handle,payload,len(payload))==1, "valid buffer rejected")
    finally:
        abi.stream_free(handle)
    return dict(invalid_rejected=len(invalid)+1, valid_queued=len(valid), max_bytes=LIMIT)


def lines(pipe, dest):
    for line in pipe:
        dest.put(line.rstrip(b"\r\n"))
    dest.put(None)


def trial(abi, exe, mode):
    env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
    env.update(STREAM_RELIABLE="1",STREAM_SECONDS="3")
    demo = "demo-text" if mode=="accepted" else "demo"
    diagnostics = tempfile.TemporaryFile()
    host = sp.Popen([exe,"host",demo,"127.0.0.1:0"],env=env,stdin=sp.PIPE,
                    stdout=sp.PIPE,stderr=diagnostics)
    output = queue.Queue()
    reader = threading.Thread(target=lines,args=(host.stdout,output),daemon=True)
    reader.start()
    session = abi.stream_new()
    worker = None
    seen = collections.Counter()
    status = []
    client_errors = []
    received = queue.Queue()
    opened = threading.Event()

    def send(command):
        host.stdin.write(command+b"\n")
        host.stdin.flush()

    def read():
        line = output.get(timeout=8)
        check(line is not None,"unexpected host shutdown")
        return line

    @EVENT
    def callback(_,kind,data,n):
        seen[kind] += 1
        if kind==8:
            message = c.string_at(data,n).lower()
            client_errors.append("early_eof" if b"early" in message or b"finished" in message
                                 else "reset" if b"reset" in message else "other")
        if kind==12:
            return int(mode!="disabled")
        if kind==13:
            status.append(c.string_at(data,n))
        if kind==14:
            received.put(c.string_at(data,n))
        if kind in (4,8):
            opened.set()
        return 0

    try:
        bound = re.match(rb"Host (127\.0\.0\.1:(\d+)) / "+demo.encode()+rb"\b",read())
        check(bound and int(bound[2])>4344,"unexpected demo endpoint")
        invite = read()
        check(invite and b"." in invite, "missing invite")
        worker = threading.Thread(target=abi.stream_run,
                                  args=(session,bound[1],invite,None,callback))
        worker.start()
        check(opened.wait(10),"session setup timed out")
        lengths = []
        if seen[4] and mode=="accepted":
            extra = re.fullmatch(rb"extras 1 (\d+)",read())
            check(extra and status==[b"on"],"missing text grant")
            prefix = extra[1]+b" 1 "
            for invalid in (b"\xff",b"x\0y",BOUNDARY+b"!"):
                send(prefix+base64.b64encode(invalid))
            # Queue three back-to-back frames before reading even the first reply.
            outgoing = (b"x","Olá\n🌐".encode(),BOUNDARY)
            incoming = (b"y","Volta 🌍".encode(),"Á".encode()*8192)
            for payload in outgoing:
                check(abi.stream_text(session,payload,len(payload))==1,"send failed")
            for payload in incoming:
                send(prefix+base64.b64encode(payload))
            for payload,reverse in zip(outgoing,incoming):
                check(read()==b"extra 1 "+base64.b64encode(payload),"mobile to host mismatch")
                check(received.get(timeout=3)==reverse,"host to mobile mismatch")
                lengths.append([len(payload),len(reverse)])
        elif seen[4]:
            # Queue admission does not promise remote delivery.
            check(abi.stream_text(session,b"test",4)==1,"queue rejected valid text")
        worker.join(12)
        check(not worker.is_alive(),"session did not finish")
        host.stdin.close()
        exit_code = host.wait(timeout=19)
        diagnostics.seek(0)
        stderr = diagnostics.read()
        timeout = ("ack" if "prazo de confirmação final".encode() in stderr else
                   "video" if "prazo de confirmação do fluxo".encode() in stderr else None)
        reader.join(timeout=2)
        check(not reader.is_alive(), "host stdout did not close")
        unexpected = any(line and line.startswith((b"extra ",b"extras ")) for line in output.queue)
        expected = {"accepted":[b"on"],"refused":[b"off"],"disabled":[]}[mode]
        passed = (exit_code==0 and not unexpected and seen[12]==1 and seen[4]==1 and seen[5]>=8
                  and not seen[8] and not seen[23] and status==expected
                  and seen[14]==(3 if mode=="accepted" else 0) and received.empty())
        return dict(mode=mode, events=dict(seen), host_exit=exit_code,
                    byte_counts_mobile_host=lengths, passed=passed, host_timeout=timeout,
                    client_errors=client_errors)
    finally:
        if worker is not None:
            abi.stream_stop(session)
            worker.join()
        abi.stream_free(session)
        if host.poll() is None:
            host.terminate()
        host.wait(timeout=5)
        reader.join(timeout=2)
        host.stdin.close()
        host.stdout.close()
        diagnostics.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host",type=Path,default=bridge["ROOT"]/"target/debug/stream")
    parser.add_argument("--without-fixture",action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        exe = args.host.resolve()
        abi = bridge["load"](root/"bridge.dylib")
        abi.stream_text.argtypes = [c.c_void_p,c.c_char_p,c.c_int32]
        abi.stream_text.restype = c.c_int32
        result = dict(sha256={p.name:hashlib.sha256(p.read_bytes()).hexdigest()
                             for p in (exe,bridge["LIB"])}, limits=limits(abi))
        modes = ["disabled","refused"]
        if not args.without_fixture:
            modes.append("accepted")
        result["trials"] = [trial(abi,exe,m) for m in modes]
        print(json.dumps(result,indent=2))
        return int(not all(t["passed"] for t in result["trials"]))


if __name__=="__main__":
    raise SystemExit(main())
