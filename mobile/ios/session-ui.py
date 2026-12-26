"""Run real simulator controls against a temporary, synthetic loopback stream."""
from pathlib import Path
import os, subprocess as sp, sys, select
root = Path(__file__).resolve().parents[2]
env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
test = "testOfflineTransfer" if "--transfer" in sys.argv else "testVideoControls"
env.update(STREAM_SECONDS="180" if "--transfer" in sys.argv else "90", STREAM_RELIABLE="1", STREAM_FPS="30", STREAM_ENCODER="libx264")
if "--resume" in sys.argv:
    test = "testSavedReconnect"
catalog = "--catalog" in sys.argv
denied = "--catalog-denied" in sys.argv
if catalog or denied:
    if "--resume" in sys.argv or "--transfer" in sys.argv or (catalog and denied):
        raise SystemExit("Choose one scenario")
    test = "testLiveCatalog"
    if catalog: env["STREAM_DEMO_SESSIONS"] = "3"
text_mode = "--text" in sys.argv
text_denied = "--text-denied" in sys.argv
if text_mode or text_denied:
    if test != "testVideoControls" or (text_mode and text_denied):
        raise SystemExit("Choose one scenario")
    test = "testTextExchange"
    env["STREAM_SECONDS"] = "180"
scroll = "--scroll" in sys.argv
if "--direct" in sys.argv or scroll:
    if test != "testVideoControls":
        raise SystemExit("Choose one scenario")
    test = "testTwoFingerScroll" if scroll else "testDirectTouch"
    # Only this source grants full control, which the wheel needs.
    if scroll: env["STREAM_DEMO_SESSIONS"] = "1"
build = "--no-build" not in sys.argv
if build:
    sp.run(["xcodegen","generate"],cwd=root/"mobile/ios",check=True)
args = ["xcodebuild","-project","Stream.xcodeproj","-scheme","Stream","-configuration","Debug",
        "-destination","platform=iOS Simulator,id="+sys.argv[1],"-derivedDataPath","../../target/ios",
        "-parallel-testing-enabled","NO","-collect-test-diagnostics","never",
        "-only-testing:StreamUITests/SessionTests/"+test]
if build:
    sp.run(args+["build-for-testing"],cwd=root/"mobile/ios",check=True)
if "--resume" in sys.argv:
    import errno, shutil, socket, tempfile, time
    from concurrent.futures import ThreadPoolExecutor
    def command(line):
        host.stdin.write((line+"\n").encode())
        host.stdin.flush()

    def response(prefix):
        assert select.select([host.stdout],[],[],240 if prefix == b"idle" else 10)[0], "Host timeout"
        line = host.stdout.readline().strip()
        assert line.startswith(prefix), "Unexpected host state"
        return line[len(prefix):]

    def serve():
        # The QUIC endpoint may still be draining after the agent signals idle.
        deadline = time.monotonic() + 8
        while True:
            try:
                with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
                    probe.bind(("127.0.0.1", 4343))
                break
            except OSError as error:
                if error.errno != errno.EADDRINUSE or time.monotonic() >= deadline:
                    raise
                time.sleep(.05)
        command("serve test demo")
        response(b"Paired ")

    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        exe = folder/"stream-test"
        shutil.copy2(root/"target/release/stream",exe)
        vault = folder/"peer-vault"
        vault.write_text("""#!/bin/sh
    set -euC
    umask 077
    test "$2" = host-test.bin
    case "$1" in
        add) cat > "$HOME/$2" ;;
        read) cat "$HOME/$2" ;;
        *) exit 1 ;;
    esac
    """)
        vault.chmod(0o700)
        env = dict(HOME=tmp,PATH=os.environ["PATH"],STREAM_SECONDS="60",STREAM_RELIABLE="1",
                   STREAM_ENCODER="libx264",STREAM_FPS="30",STREAM_UI_VIEW="1")
        host = sp.Popen([exe,"agent","127.0.0.1:4343"],env=env,stdin=sp.PIPE,stdout=sp.PIPE,bufsize=0)
        try:
            command("pair test view")
            token = response(b"pairing ").decode()
            serve()
            runner = sp.Popen(args+["test-without-building"],cwd=root/"mobile/ios",
                              env=dict(os.environ,TEST_RUNNER_STREAM_LOOPBACK=token),
                              stdout=sp.PIPE,stderr=sp.STDOUT,text=True)
            def sessions():
                for index in range(4):
                    response(b"idle")
                    if index < 3:
                        serve()
                return True
            with ThreadPoolExecutor(max_workers=1) as pool:
                done = pool.submit(sessions)
                try:
                    output,_ = runner.communicate(timeout=240)
                    print(output.replace(token,"[removed]"))
                    assert runner.returncode == 0 and test + "]' passed" in output
                    assert done.result(timeout=10)
                finally:
                    if runner.poll() is None:
                        runner.kill()
                        runner.wait()
                    host.terminate()
            print("OK four sessions, reconnect, explicit exit, dismissal, temporary access")
        finally:
            host.terminate()
            host.wait(timeout=5)
    sys.exit(0)
if text_mode or text_denied:
    from threading import Thread
    from base64 import b64encode
    from queue import Queue
    events = Queue()
    def answer():
        nonce = None
        for line in host.stdout:
            parts = line.split()
            if parts[:2] == ["extras","1"] and len(parts)==3:
                nonce = parts[2]
                events.put("allowed")
            elif parts[:2] == ["extra","1"]:
                if not nonce or parts[2:] != [b64encode(b"ping").decode()]:
                    events.put("unexpected")
                    return
                reply = b64encode(b"Resposta do Mac").decode()
                host.stdin.write(f"{nonce} 1 {reply}\n")
                host.stdin.flush()
                events.put("answered")
            elif line.rstrip().endswith(" blocos enviados") and int(parts[0])>0:
                events.put("video")
    mode = "demo-text" if text_mode else "demo"
    host = sp.Popen([root/"target/debug/stream","host",mode,"127.0.0.1:4343"],
                    env=env,stdout=sp.PIPE,stdin=sp.PIPE,text=True)
    try:
        assert select.select([host.stdout],[],[],10)[0]
        host.stdout.readline()
        token = host.stdout.readline().strip()
        assert "." in token
        reader = Thread(target=answer,daemon=True)
        reader.start()
        result = sp.run(args+["test-without-building"],cwd=root/"mobile/ios",timeout=300,
                        env={**os.environ,"TEST_RUNNER_STREAM_TEXT_LOOPBACK":token,
                             "TEST_RUNNER_STREAM_TEXT_DENIED":str(int(text_denied))},
                        stdout=sp.PIPE,stderr=sp.STDOUT,text=True)
        print(result.stdout.replace(token,"[removed]"))
        result.check_returncode()
        assert test + "]' passed" in result.stdout
        host.stdin.close()
        assert host.wait(timeout=10)==0
        reader.join(timeout=3)
        assert not reader.is_alive()
        assert list(events.queue) == (["allowed","answered","video"] if text_mode else ["video"])
        print("OK text",list(events.queue))
    finally:
        if host.poll() is None:
            host.terminate()
            host.wait(timeout=8)
    sys.exit(0)
binary = root/("target/debug/stream" if catalog or scroll else "target/release/stream")
host = sp.Popen([binary,"host","demo-catalog" if catalog or scroll else "demo","127.0.0.1:4343"],
                env=env,stdout=sp.PIPE,text=True)
try:
    assert select.select([host.stdout],[],[],10)[0]
    host.stdout.readline()
    token = host.stdout.readline().strip()
    assert "." in token
    result = sp.run(args+["test-without-building"],cwd=root/"mobile/ios",timeout=240,
                    env={**os.environ, ("TEST_RUNNER_STREAM_CATALOG_LOOPBACK" if catalog or denied else "TEST_RUNNER_STREAM_LOOPBACK"): token,
                         "TEST_RUNNER_STREAM_CATALOG_DENIED": "1" if denied else "0",
                         "TEST_RUNNER_STREAM_SCROLL_DIRECT": "1" if "--direct" in sys.argv else "0"},
                    stdout=sp.PIPE,stderr=sp.STDOUT,text=True)
    print(result.stdout.replace(token,"[removed]"))
    result.check_returncode()
    assert test + "]' passed" in result.stdout
    assert host.wait(timeout=8)==0
    events = host.stdout.read().splitlines()
    frames = [int(line.split()[0]) for line in events if line.endswith(" blocos enviados")]
    assert len(frames) == (3 if catalog else 1) and min(frames)>0, frames
    if catalog:
        actions = [line for line in events if line.startswith("catalog ")]
        assert actions == ["catalog ready","catalog denied 1","catalog opened 0",
                           "catalog ready","catalog resumed 0","catalog closed 0"], actions
        print("Verified catalog events:", actions)
    print("Viewer stopped cleanly after",frames,"blocks")
finally:
    if host.poll() is None:
        host.terminate()
    host.wait(timeout=8)
