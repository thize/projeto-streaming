"""Exercise local address lookup and refusal without starting screen capture."""
import argparse, base64, hashlib, socket
import json, os, queue, shutil, subprocess as sp, tempfile, threading, uuid
from pathlib import Path

root = Path(__file__).resolve().parents[1]
env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}

def start(*args):
    p = sp.Popen([exe,*args],env=env,stdin=sp.PIPE,stdout=sp.PIPE,text=True)
    p.events = queue.Queue()
    def read():
        for line in p.stdout:
            p.events.put(line.split())
    threading.Thread(target=read,daemon=True).start()
    return p

def check(ip, endpoint):
    host = start("available",endpoint)
    try:
        assert host.events.get(timeout=8) == ["available"]
        client = start("connect",endpoint)
        try:
            assert client.events.get(timeout=8) == ["looking"]
            request, source, code = host.events.get(timeout=8)
            assert request == "request" and source == ip and len(code)==6 and code.isdecimal()
            assert client.events.get(timeout=8) == ["compare",code]
            host.stdin.write("deny "+code+"\n")
            host.stdin.flush()
            assert host.events.get(timeout=8) == ["available"]
            assert client.wait(timeout=8) != 0 and client.events.empty()
            assert json.loads(sp.check_output([exe,"permissions"],env=env)) == []
            print(ip, "comparison matched, refusal preserved empty permissions")
        finally:
            if client.poll() is None:
                client.kill()
                client.wait()
    finally:
        host.stdin.close()
        try:
            host.wait(timeout=5)
        except sp.TimeoutExpired:
            host.kill()
            host.wait()

def check_retry():
    # Only the discovery socket is needed. Invalid DER prevents any QUIC connection.
    hello = b"STREAM-CERT-1"
    cert = b"synthetic-peer"
    pin = hashlib.sha256(cert).hexdigest()
    account = "client-lan-" + pin[:40] + ".bin"
    vault = path/"peer-vault"

    def attempt(paired, advertised, expected):
        with socket.socket(socket.AF_INET6, socket.SOCK_DGRAM) as discovery:
            discovery.bind(("::1", 4344))
            discovery.settimeout(5)
            with sp.Popen([exe, "reconnect", "[::1]:4343", pin], env=env,
                          stdin=sp.DEVNULL, stdout=sp.PIPE, stderr=sp.PIPE, text=True) as client:
                try:
                    request, source = discovery.recvfrom(256)
                    assert request == hello
                    discovery.sendto(hello + bytes([paired]) + advertised, source)
                    out, err = client.communicate(timeout=5)
                    assert client.returncode != 0 and out.splitlines() == ["looking", *expected], (out, err)
                finally:
                    if client.poll() is None:
                        client.kill()

    attempt(False, cert, ["retry-refused"])
    attempt(True, b"replacement", ["retry-refused"])
    attempt(True, cert, ["trusted"])
    # A matching credential reaches the TLS parser. Never use a real certificate here.
    def encoded(data):
        return base64.urlsafe_b64encode(data).rstrip(b"=")
    try:
        sp.run([vault, "add", account], input=encoded(cert)+b"."+encoded(os.urandom(32)), check=True)
        attempt(True, cert, ["trusted", "peer-cert "+pin, "code"])
    finally:
        sp.run([vault, "delete", account], check=True)
    assert json.loads(sp.check_output([exe,"permissions"],env=env)) == []
    print("OK reconnect refuses unenrolled host, replaced certificate and absent credential; matching pin reaches TLS")

parser = argparse.ArgumentParser()
parser.add_argument("--retry-only", action="store_true")
args = parser.parse_args()

with tempfile.TemporaryDirectory(dir=root/"target") as tmp:
    path = Path(tmp)
    exe = path/"stream"
    shutil.copy2(root/"target/release/stream",exe)
    service = "local.stream.test."+uuid.uuid4().hex
    source = (root/"macos/PeerVault.swift").read_text()
    assert "local.stream.pair.v1" in source
    swift = path/"PeerVault.swift"
    swift.write_text(source.replace("local.stream.pair.v1",service))
    sp.run(["swiftc",swift,"-o",path/"peer-vault"],check=True)
    check_retry()
    if not args.retry_only:
        check("127.0.0.1","127.0.0.1:4343")
        check("::1","[::1]:4343")
