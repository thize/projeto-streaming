"""Reconnect through real QUIC to synthetic video, with local discovery and isolated credentials."""
import base64, hashlib, os, shutil, socket, subprocess as sp, tempfile, uuid
from pathlib import Path

root = Path(__file__).resolve().parents[1]
env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
env.update(STREAM_NATIVE="1", STREAM_LISTEN="0", STREAM_RELIABLE="1", STREAM_SECONDS="3")
endpoint = "[::1]:4343"

def run_client(discovery, invite, early):
    cert = base64.urlsafe_b64decode(invite.split(b".")[0] + b"===")
    pin = hashlib.sha256(cert).hexdigest()
    account = "client-lan-" + pin[:40] + ".bin"
    try:
        sp.run([vault, "add", account], input=invite, check=True)
        with sp.Popen([exe, "reconnect", endpoint, pin], env=env, stdin=sp.DEVNULL,
                      stdout=sp.PIPE, stderr=sp.PIPE, text=True) as client:
            try:
                message, source = discovery.recvfrom(256)
                assert message == b"STREAM-CERT-1"
                discovery.sendto(message + b"\x01" + cert, source)
                output, log = client.communicate(timeout=30)
                print(log, end="")
                events = output.splitlines()
                assert client.returncode == 0, events
                assert "peer-cert "+pin in events and "trusted" in events
                assert events.index("authenticated") < events.index("connected")
                if early:
                    assert "player-closed" in events, events
                else:
                    assert "player-closed" not in events, events
                    assert "VideoToolbox decoded=180 " in log and "gpuErrors=0" in log, log
                assert "saving" not in events and not any(e.startswith("compare ") for e in events)
            finally:
                if client.poll() is None:
                    client.kill()
    finally:
        sp.run([vault, "delete", account], check=True)

with tempfile.TemporaryDirectory(dir=root/"target") as tmp:
    path = Path(tmp)
    exe, vault = path/"stream", path/"peer-vault"
    for name in ["stream", "metal-player"]:
        shutil.copy2(root/"target/release"/name, path/name)
    service = "local.stream.test."+uuid.uuid4().hex
    source = (root/"macos/PeerVault.swift").read_text()
    assert "local.stream.pair.v1" in source
    swift = path/"PeerVault.swift"
    swift.write_text(source.replace("local.stream.pair.v1", service))
    sp.run(["swiftc", swift, "-o", vault], check=True)
    with socket.socket(socket.AF_INET6, socket.SOCK_DGRAM) as discovery:
        discovery.bind(("::1", 4344))
        discovery.settimeout(10)
        for early in (False, True):
            if early:
                # Replace only the private copy. Exit cleanly while the host is still sending.
                stub = path/"metal-player"
                stub.unlink()
                stub.write_text("#!/usr/bin/env python3\nimport sys, time\nassert len(sys.stdin.buffer.read(262144)) == 262144\n"
                                # The client reports "connected" only after the player shows an image.
                                "print('first_frame_rendered=1 size=640x360 codec=H.264', file=sys.stderr, flush=True)\ntime.sleep(.3)\n")
                stub.chmod(0o700)
            with sp.Popen([exe, "host", "demo", endpoint], env=env, stdout=sp.PIPE) as host:
                try:
                    assert b" / demo." in host.stdout.readline()
                    run_client(discovery, host.stdout.readline().strip(), early)
                    output, _ = host.communicate(timeout=10)
                    assert host.returncode == 0 and int(output.split()[0]) > 0, output
                    print("OK IPv6 QUIC reconnect", "early exit" if early else "Metal playback", output.decode().strip())
                finally:
                    if host.poll() is None:
                        host.kill()
