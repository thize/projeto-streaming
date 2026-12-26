"""Two isolated iOS identities on one dedicated simulator, using only synthetic video.

Run python3 mobile/ios/pair-multiple.py UDID after mobile/ios/build.sh.
Requires loopback UDP 4343 and 4344, the release CLI and ffmpeg.
"""
import argparse
from contextlib import contextmanager, ExitStack
import json
import os
from pathlib import Path
import queue
import re
import shutil
import subprocess as sp
import tempfile
import threading
import time
import uuid

from synthetic_host import DETAILS, install_synthetic_source, VideoProbe

ROOT = Path(__file__).resolve().parents[2]
BUNDLE = "local.stream.mobile"
ENV = {k:v for k,v in os.environ.items() if not k.startswith(("STREAM_", "SIMCTL_CHILD_STREAM_"))}


def service():
    return "local.stream.test." + uuid.uuid4().hex


@contextmanager
def sharing(exe, enroll=False):
    env = dict(ENV, STREAM_RELIABLE="1", STREAM_UI_VIEW="1", STREAM_LIMIT="4", STREAM_FPS="30")
    if enroll:
        env["STREAM_ENROLL"] = "1"
    host = sp.Popen([exe,"available","127.0.0.1:4343"], env=env, stdin=sp.PIPE, stdout=sp.PIPE, text=True)
    events = queue.Queue()

    def reader():
        for line in host.stdout:
            if line.strip() and line.split()[0] not in DETAILS:
                events.put(line.split())
        events.put(["EOF"])

    def expect(name):
        try:
            row = events.get(timeout=18)
        except queue.Empty:
            raise RuntimeError("Timeout waiting for " + name) from None
        if row[0] != name:
            raise RuntimeError(f"Expected {name}, got {row}")
        return row

    def approve():
        _, ip, code = expect("request")
        if ip != "127.0.0.1" or not re.fullmatch(r"[0-9]{6}",code):
            raise RuntimeError("Unexpected pairing request")
        host.stdin.write("view " + code + "\n")
        host.stdin.flush()
        expect("view")

    threading.Thread(target=reader, daemon=True).start()
    try:
        expect("available")
        yield expect, approve
    finally:
        host.stdin.close()
        try:
            host.wait(timeout=6)
        except sp.TimeoutExpired:
            host.kill()
            host.wait()
        host.stdout.close()


def run(device):
    first, second = service(), service()
    with tempfile.TemporaryDirectory(dir=ROOT/"target") as folder, ExitStack() as cleanup:
        path = Path(folder)
        exe, vault = path/"stream", path/"peer-vault"
        shutil.copy2(ROOT/"target/release/stream",exe)
        install_synthetic_source(path, chosen=True)
        source = (ROOT/"macos/PeerVault.swift").read_text()
        if source.count("local.stream.pair.v1") != 1:
            raise RuntimeError("Cannot isolate Mac vault")
        swift = path/"PeerVault.swift"
        swift.write_text(source.replace("local.stream.pair.v1",service()))
        sp.run(["swiftc",swift,"-o",vault],check=True)

        def accounts():
            return json.loads(sp.check_output([vault,"list","host"], env=ENV))

        def clear_mac():
            for name in accounts():
                sp.run([vault,"delete",name],check=True,env=ENV)
            if accounts():
                raise RuntimeError("Mac fixture credentials remained")

        def records():
            rows = json.loads(sp.check_output([exe,"permissions"],env=ENV))
            return {row["id"]:row for row in rows}

        def revoke(row):
            sp.run([exe,"revoke-peer",row["id"],row["revision"]],check=True,env=ENV)

        def launch(identity, clean=False):
            env = dict(ENV)
            if clean:
                env["SIMCTL_CHILD_STREAM_TEST_CLEAN"] = identity
            else:
                env.update(SIMCTL_CHILD_STREAM_TEST_PAIR=identity,SIMCTL_CHILD_STREAM_AUDIO_PROBE="1")
            sp.run(["xcrun","simctl","launch","--terminate-running-process",device,BUNDLE,"-hosts","()"],
                   env=env,check=True,stdout=sp.DEVNULL)
            if clean:
                # simctl returns before SwiftUI onAppear executes SecItemDelete.
                time.sleep(2)

        cleanup.callback(clear_mac)
        if records():
            raise RuntimeError("Mac fixture must start empty")
        sp.run(["xcrun","simctl","install",device,ROOT/"target/ios/Build/Products/Debug-iphonesimulator/Stream.app"],
               env=ENV,check=True)
        probe = VideoProbe(device,BUNDLE)
        cleanup.callback(probe.video.with_name("stream-test-pcm").unlink, missing_ok=True)
        cleanup.callback(probe.reset)
        cleanup.callback(sp.run,["xcrun","simctl","terminate",device,BUNDLE],env=ENV,check=False)
        cleanup.callback(launch,first,True)
        cleanup.callback(launch,second,True)

        def playback(expect):
            expect("viewing")
            started = time.monotonic()
            expect("view")
            if time.monotonic()-started < 3.5:
                raise RuntimeError("Synthetic stream ended early")
            probe.verify(minimum=90)

        with sharing(exe) as (expect, approve):
            probe.reset()
            launch(first)
            approve()
            playback(expect)
            before = records()
            assert set(before) == {"mac-screen"} and before["mac-screen"]["profile"] == "View"
            print("OK first registration",flush=True)

        with sharing(exe,enroll=True) as (expect, approve):
            launch(second)
            approve()
            playback(expect)
            both = records()
            assert len(both) == 2 and both["mac-screen"] == before["mac-screen"]
            new_id, = both.keys() - before.keys()
            assert re.fullmatch(r"mac-screen-[0-9a-f]{16}",new_id)
            assert both[new_id]["profile"] == "View"
            assert both[new_id]["revision"] == before["mac-screen"]["revision"]
            print("OK two registrations with distinct IDs",flush=True)

            launch(first)
            expect("viewing")
            time.sleep(1)
            revoke(before["mac-screen"])
            expect("view")
            assert records() == {new_id:both[new_id]}
            # Terminate the interrupted player before clearing its probe files.
            sp.run(["xcrun","simctl","terminate",device,BUNDLE],env=ENV,check=True)
            probe.reset()
            launch(first)
            # A rejected saved key returns to idle without viewing or a new JOIN.
            assert expect("host-error")[1] == "auth-failed"
            expect("view")
            # finishProbe writes zero counters even when authentication fails.
            probe.verify_denied()
            assert records() == {new_id:both[new_id]}
            print("OK revoked first identity rejected",flush=True)

            launch(second)
            playback(expect)
            assert records() == {new_id:both[new_id]}
            revoke(both[new_id])
            expect("available")
            assert not records()
            print("OK survivor resumed without approval, final revocation cleared host",flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("device",help="Dedicated booted simulator UDID")
    run(parser.parse_args().device)
