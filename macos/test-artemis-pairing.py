"""End-to-end Artemis/Apollo pairing test over loopback QUIC with isolated Keychain & synthetic video.

Verifies:
1. Always-on host advertises STREAM-INFO-1 (name + has_password=false).
2. 4-digit PIN pairing: PIN never leaks on host stdout; wrong PIN fails cleanly with empty roster.
3. Exact PIN pairs with Desktop grant + client name, immediately connects and streams.
4. Second connection reuses saved credential with zero PIN ('trusted' -> 'connected').
5. Permanent host password toggles live without restarting host, never pollutes permissions(),
   rejects wrong password, and pairs permanently on valid password.
6. Client-driven CP2 StreamProfile negotiation dynamically switches resolution, FPS, bitrate,
   and codec on the same running host and honors STREAM_HOST_MAX_KBPS ceiling.
7. Revoking a peer causes next connect-artemis to receive 'revoked' and re-enter PIN pairing.
"""
import json, os, queue, shutil, subprocess as sp, sys, tempfile, threading, time, uuid
from pathlib import Path

root = Path(__file__).resolve().parents[1]
sys.dont_write_bytecode = True
sys.path.insert(0, str(root / "mobile/ios"))
from synthetic_host import install_synthetic_source

BASE_ENV = {k: v for k, v in os.environ.items() if not k.startswith("STREAM_")}
BASE_ENV.update(
    STREAM_RELIABLE="1",
    STREAM_UI_VIEW="1",
    STREAM_LIMIT="2",
    STREAM_SECONDS="2",
    STREAM_FPS="30",
    STREAM_MAX_HEIGHT="720",
    STREAM_LISTEN="0",
    STREAM_NATIVE="1",
    STREAM_HOST_NAME="HostArtemis",
    STREAM_HOST_MAX_KBPS="20000",
)
ENDPOINT = "127.0.0.1:4343"


def start_proc(exe, args, env, stdin_pipe=True):
    p = sp.Popen(
        [str(exe), *args],
        env=env,
        stdin=sp.PIPE if stdin_pipe else sp.DEVNULL,
        stdout=sp.PIPE,
        stderr=sp.PIPE,
        text=True,
    )
    p.events = queue.Queue()
    p.stderr_lines = []

    def read_out():
        for line in p.stdout:
            p.events.put(line.strip())

    def read_err():
        for line in p.stderr:
            p.stderr_lines.append(line.strip())

    threading.Thread(target=read_out, daemon=True).start()
    threading.Thread(target=read_err, daemon=True).start()
    return p


def wait_for(proc, pred, timeout=15, desc="event"):
    deadline = time.monotonic() + timeout
    seen = []
    while time.monotonic() < deadline:
        rem = max(0.05, deadline - time.monotonic())
        try:
            line = proc.events.get(timeout=rem)
        except queue.Empty:
            break
        seen.append(line)
        if pred(line):
            return line, seen
    raise RuntimeError(f"Timeout waiting for {desc}; seen={seen}; stderr={proc.stderr_lines[-10:]}")


def stop_proc(proc):
    if proc.poll() is None:
        if proc.stdin:
            try:
                proc.stdin.close()
            except Exception:
                pass
        try:
            proc.wait(timeout=5)
        except sp.TimeoutExpired:
            proc.kill()
            proc.wait()


def main():
    release = root / "target/release"
    with tempfile.TemporaryDirectory(dir=root / "target", prefix="artemis-e2e-") as tmp:
        path = Path(tmp)
        exe = path / "stream"
        vault_bin = path / "peer-vault"
        shutil.copy2(release / "stream", exe)
        install_synthetic_source(path)
        capture_log = path / "capture-requests.log"
        # Override synthetic screen-host so it accepts any client-negotiated fps/res/codec while logging args.
        (path / "screen-host").write_text(f"""#!/bin/sh
set -eu
test "$1" = 0
printf "%s %s %s %s\\n" "$2" "${{STREAM_MAX_WIDTH:-0}}" "${{STREAM_MAX_HEIGHT:-0}}" "${{STREAM_MAC_CODEC:-h264}}" >> "{capture_log}"
exec ffmpeg -nostdin -v error -re -f lavfi -i testsrc2=size=640x360:rate=30 \\
    -t "$STREAM_LIMIT" -c:v libx264 -threads 2 -preset ultrafast -tune zerolatency \\
    -bf 0 -g 30 -pix_fmt yuv420p -f h264 pipe:1
""")
        (path / "screen-host").chmod(0o700)
        # Lightweight player stub that reads a chunk and exits cleanly (no GUI/Metal window needed).
        # The client reports "connected" only after the player shows an image.
        stub = path / "metal-player"
        stub.write_text("#!/usr/bin/env python3\nimport sys, time\nsys.stdin.buffer.read(65536)\n"
                        "print('first_frame_rendered=1 size=640x360 codec=H.264', file=sys.stderr, flush=True)\ntime.sleep(.3)\n")
        stub.chmod(0o700)

        service = "local.stream.test." + uuid.uuid4().hex
        src = (root / "macos/PeerVault.swift").read_text()
        assert "local.stream.pair.v1" in src
        vault_src = path / "PeerVault.swift"
        vault_src.write_text(src.replace("local.stream.pair.v1", service))
        sp.run(["swiftc", str(vault_src), "-o", str(vault_bin)], check=True)

        created_accounts = set()

        def track_cleanup():
            # Delete password + any host/client records in the isolated test Keychain service.
            try:
                out = sp.check_output([str(exe), "permissions"], env=BASE_ENV, text=True)
                for row in json.loads(out):
                    created_accounts.add(f"host-{row['id']}.bin")
            except Exception:
                pass
            created_accounts.add("secret-host-password.bin")
            for acc in list(created_accounts):
                sp.run([str(vault_bin), "delete", acc], stdout=sp.DEVNULL, stderr=sp.DEVNULL)

        dev1_env = dict(BASE_ENV, STREAM_DEVICE_ID="11111111111111111111111111111111")
        dev2_env = dict(BASE_ENV, STREAM_DEVICE_ID="22222222222222222222222222222222")

        host = start_proc(exe, ["available", ENDPOINT], BASE_ENV)
        try:
            # 1. Host starts available & answers STREAM-INFO-1 with name + has_password=false
            wait_for(host, lambda l: l == "available", desc="host available")
            info = json.loads(sp.check_output([str(exe), "probe-host", ENDPOINT], env=BASE_ENV, text=True))
            assert info["name"] == "HostArtemis" and info["has_password"] is False, info
            print("OK 1. probe-host returns hostname and has_password=false")

            # 2. Wrong PIN fails cleanly and leaves permissions empty
            c1 = start_proc(exe, ["connect-artemis", ENDPOINT, "TestClient"], dev1_env)
            try:
                pin_line, _ = wait_for(c1, lambda l: l.startswith("pin "), desc="client pin")
                pin = pin_line.split()[1]
                assert len(pin) == 4 and pin.isdigit(), pin
                req_line, host_seen = wait_for(host, lambda l: l.startswith("pin-request "), desc="host pin-request")
                assert req_line == "pin-request 127.0.0.1 TestClient", req_line
                assert all(pin not in line for line in host_seen), "PIN leaked on host stdout!"
                wrong = "0000" if pin != "0000" else "9999"
                host.stdin.write(f"pin {wrong}\n")
                host.stdin.flush()
                wait_for(host, lambda l: l == "pin-wrong", desc="host pin-wrong")
                wait_for(c1, lambda l: l == "pin-wrong", desc="client pin-wrong")
                assert c1.wait(timeout=8) != 0
                assert json.loads(sp.check_output([str(exe), "permissions"], env=BASE_ENV)) == []
                print("OK 2. wrong PIN rejected without saving peer or leaking PIN")
            finally:
                stop_proc(c1)

            # 3. Correct PIN pairs permanently with Desktop grant + client name and streams immediately
            c2 = start_proc(exe, ["connect-artemis", ENDPOINT, "TestClient"], dev1_env)
            try:
                pin_line, _ = wait_for(c2, lambda l: l.startswith("pin "), desc="client pin 2")
                pin = pin_line.split()[1]
                wait_for(host, lambda l: l == "pin-request 127.0.0.1 TestClient", desc="host pin-request 2")
                host.stdin.write(f"pin {pin}\n")
                host.stdin.flush()
                wait_for(host, lambda l: l.startswith("pin-paired "), desc="host pin-paired")
                _, seen2 = wait_for(c2, lambda l: l == "connected", desc="client connected")
                assert "paired" in seen2 and "authenticated" in seen2, seen2
                fp = next(l.split()[1] for l in seen2 if l.startswith("peer-cert "))
                created_accounts.add(f"client-lan-{fp[:40]}.bin")
                c2.wait(timeout=10)
                perms = json.loads(sp.check_output([str(exe), "permissions"], env=BASE_ENV))
                assert len(perms) == 1 and perms[0]["profile"] == "Desktop" and perms[0].get("name") == "TestClient" and perms[0].get("perms") == "0x3f", perms
                sp.run([str(exe), "set-peer-perms", perms[0]["id"], perms[0]["revision"], "0x15"], env=BASE_ENV, check=True)
                perms_upd = json.loads(sp.check_output([str(exe), "permissions"], env=BASE_ENV))
                assert perms_upd[0].get("perms") == "0x15", perms_upd
                sp.run([str(exe), "set-peer-perms", perms_upd[0]["id"], perms_upd[0]["revision"], "0x3f"], env=BASE_ENV, check=True)
                print("OK 3. valid PIN pairs permanently (Desktop + name + perms) and set-peer-perms updates live")
            finally:
                stop_proc(c2)

            # 4. Subsequent connect-artemis skips PIN and connects as trusted
            c3 = start_proc(exe, ["connect-artemis", ENDPOINT, "TestClient"], dev1_env)
            try:
                _, seen3 = wait_for(c3, lambda l: l == "connected", desc="trusted reconnect")
                assert "trusted" in seen3 and not any(l.startswith("pin ") for l in seen3), seen3
                c3.wait(timeout=10)
                print("OK 4. repeat connection reuses saved credential without PIN")
            finally:
                stop_proc(c3)

            # 4b. Same running host negotiates distinct client-driven CP2 profiles & respects STREAM_HOST_MAX_KBPS
            cp2_cases = [
                (
                    {"STREAM_CLIENT_WIDTH": "1280", "STREAM_CLIENT_HEIGHT": "720", "STREAM_CLIENT_FPS": "30", "STREAM_CLIENT_KBPS": "4000", "STREAM_CLIENT_CODEC": "h264"},
                    "session-profile 1280x720 30fps 4000kbps h264_videotoolbox",
                    "30 1280 720 h264",
                ),
                (
                    {"STREAM_CLIENT_WIDTH": "1920", "STREAM_CLIENT_HEIGHT": "1080", "STREAM_CLIENT_FPS": "60", "STREAM_CLIENT_KBPS": "12000", "STREAM_CLIENT_CODEC": "hevc", "STREAM_ACCEPT": "hevc"},
                    "session-profile 1920x1080 60fps 12000kbps hevc_videotoolbox",
                    "60 1920 1080 hevc",
                ),
                (
                    {"STREAM_CLIENT_WIDTH": "2560", "STREAM_CLIENT_HEIGHT": "1440", "STREAM_CLIENT_FPS": "60", "STREAM_CLIENT_KBPS": "35000", "STREAM_CLIENT_CODEC": "h264"},
                    "session-profile 2560x1440 60fps 20000kbps h264_videotoolbox",
                    "60 2560 1440 h264",
                ),
                (
                    {"STREAM_CLIENT_WIDTH": "0", "STREAM_CLIENT_HEIGHT": "0", "STREAM_CLIENT_FPS": "60", "STREAM_CLIENT_KBPS": "0", "STREAM_CLIENT_CODEC": "h264"},
                    "session-profile 0x0 60fps 20000kbps h264_videotoolbox",
                    "60 0 0 h264",
                ),
            ]
            for extra_env, expected_profile, expected_cap in cp2_cases:
                while not host.events.empty():
                    host.events.get_nowait()
                if capture_log.exists():
                    capture_log.unlink()
                c_env = dict(dev1_env)
                c_env["STREAM_CLIENT_PROFILE"] = "1"
                c_env.update(extra_env)
                cp = start_proc(exe, ["connect-artemis", ENDPOINT, "TestClient"], c_env)
                try:
                    prof_line, _ = wait_for(host, lambda l: l.startswith("session-profile "), desc=expected_profile)
                    assert prof_line == expected_profile, f"got {prof_line!r}, expected {expected_profile!r}"
                    wait_for(cp, lambda l: l == "connected", desc="cp2 connected")
                    cp.wait(timeout=10)
                    cap_line = capture_log.read_text().strip().splitlines()[-1]
                    assert cap_line == expected_cap, f"got capture {cap_line!r}, expected {expected_cap!r}"
                finally:
                    stop_proc(cp)
            print("OK 4b. client-driven CP2 profiles switch dynamically on same host and honor host max kbps")

            # 5. Permanent host password updates live, never pollutes permissions(), rejects wrong, pairs valid
            pw_set = sp.run([str(exe), "host-password", "set"], input="casa-segura-2026\n", env=BASE_ENV, text=True, check=True)
            assert pw_set.returncode == 0
            time.sleep(1.2)
            info2 = json.loads(sp.check_output([str(exe), "probe-host", ENDPOINT], env=BASE_ENV, text=True))
            assert info2["has_password"] is True, info2
            perms_before = json.loads(sp.check_output([str(exe), "permissions"], env=BASE_ENV))
            assert len(perms_before) == 1, perms_before

            c4 = start_proc(exe, ["connect-password", ENDPOINT, "MobilePW"], dev2_env)
            try:
                c4.stdin.write("senha-errada\n")
                c4.stdin.flush()
                wait_for(c4, lambda l: l == "password-wrong", desc="client password-wrong")
                wait_for(host, lambda l: l.startswith("password-denied "), desc="host password-denied")
                assert c4.wait(timeout=8) != 0
            finally:
                stop_proc(c4)

            c5 = start_proc(exe, ["connect-password", ENDPOINT, "MobilePW"], dev2_env)
            try:
                c5.stdin.write("casa-segura-2026\n")
                c5.stdin.flush()
                wait_for(host, lambda l: l.startswith("password-paired "), desc="host password-paired")
                _, seen5 = wait_for(c5, lambda l: l == "connected", desc="client pw connected")
                assert "paired" in seen5, seen5
                c5.wait(timeout=10)
                perms_after = json.loads(sp.check_output([str(exe), "permissions"], env=BASE_ENV))
                assert len(perms_after) == 2 and any(r.get("name") == "MobilePW" for r in perms_after), perms_after
                print("OK 5. permanent host password active live, rejects wrong, pairs permanently")
            finally:
                stop_proc(c5)

            # 5b. Re-pairing Device 2 via password (even renamed) updates the same slot without duplicating
            c5b = start_proc(exe, ["connect-password", ENDPOINT, "MobilePW-Renamed"], dev2_env)
            try:
                c5b.stdin.write("casa-segura-2026\n")
                c5b.stdin.flush()
                wait_for(host, lambda l: l.startswith("password-paired "), desc="host password re-paired")
                _, seen5b = wait_for(c5b, lambda l: l == "connected", desc="client pw re-connected")
                assert "paired" in seen5b, seen5b
                c5b.wait(timeout=10)
                perms_after_repair = json.loads(sp.check_output([str(exe), "permissions"], env=BASE_ENV))
                assert len(perms_after_repair) == 2 and any(r.get("name") == "MobilePW-Renamed" for r in perms_after_repair), perms_after_repair
                print("OK 5b. re-pairing same device_id via password updates slot in place without duplicating")
            finally:
                stop_proc(c5b)

            # 6a. Revoking the peer whose key is cached in client vault (MobilePW-Renamed) keeps host cert alive -> REV0 -> auto re-pair
            while not host.events.empty():
                host.events.get_nowait()
            mobile_row = next(r for r in perms_after_repair if r.get("name") == "MobilePW-Renamed")
            sp.run([str(exe), "revoke-peer", mobile_row["id"], mobile_row["revision"]], env=BASE_ENV, check=True)
            wait_for(host, lambda l: l == "desktop", desc="host back to desktop with remaining peer")

            c6 = start_proc(exe, ["connect-artemis", ENDPOINT, "TestClient"], dev1_env)
            try:
                pin_line6, seen6 = wait_for(c6, lambda l: l.startswith("pin "), desc="auto re-pair pin")
                assert "trusted" in seen6 and "revoked" in seen6, seen6
                pin6 = pin_line6.split()[1]
                wait_for(host, lambda l: l == "pin-request 127.0.0.1 TestClient", desc="host re-pair request")
                host.stdin.write(f"pin {pin6}\n")
                host.stdin.flush()
                wait_for(host, lambda l: l.startswith("pin-paired "), desc="host re-paired")
                wait_for(c6, lambda l: l == "connected", desc="client re-paired connected")
                c6.wait(timeout=10)
                perms_after_c6 = json.loads(sp.check_output([str(exe), "permissions"], env=BASE_ENV))
                assert len(perms_after_c6) == 1 and perms_after_c6[0].get("name") == "TestClient", perms_after_c6
                print("OK 6a. revoked peer receives REV0 and automatically re-pairs Device 1 in place")
            finally:
                stop_proc(c6)

            # 6b. Revoking all peers resets host cleanly to available
            while not host.events.empty():
                host.events.get_nowait()
            perms_final = json.loads(sp.check_output([str(exe), "permissions"], env=BASE_ENV))
            for row in perms_final:
                sp.run([str(exe), "revoke-peer", row["id"], row["revision"]], env=BASE_ENV, check=True)
            wait_for(host, lambda l: l == "available", desc="host back to available")
            print("OK 6b. revoking all peers returns host cleanly to available")

            sp.run([str(exe), "host-password", "clear"], env=BASE_ENV, check=True)
            print("PASS test-artemis-pairing")
        finally:
            stop_proc(host)
            track_cleanup()


if __name__ == "__main__":
    main()
