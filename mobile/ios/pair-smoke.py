"""From a dedicated simulator, exercise local approval, Keychain reuse and revocation.

The host uses an isolated service on loopback. Use --synthetic for generated
media, or --capture for a short screen capture. No screenshots are saved. Run after mobile/ios/build.sh.
"""
from synthetic_host import DETAILS, install_synthetic_source, VideoProbe
import json, os, pathlib, queue, shutil, subprocess as sp, sys, tempfile, threading, time, uuid
root = pathlib.Path(__file__).resolve().parents[2]
clean_env = {k:v for k,v in os.environ.items() if not k.startswith(("STREAM_", "SIMCTL_CHILD_STREAM_"))}
device = sys.argv[1] if len(sys.argv) > 1 else "booted"
bundle = "local.stream.mobile"
service = "local.stream.test." + uuid.uuid4().hex
def launch():
    sp.run(["xcrun","simctl","launch","--terminate-running-process",device,bundle,"-hosts","()"],
        env=dict(clean_env,SIMCTL_CHILD_STREAM_TEST_PAIR=service,SIMCTL_CHILD_STREAM_AUDIO_PROBE="1"),check=True)
def run():
    with tempfile.TemporaryDirectory(dir=root / "target") as folder:
        path = pathlib.Path(folder)
        exe = path / "stream"
        shutil.copy2(root / "target/release/stream",exe)
        if sys.argv[2]=="--synthetic":
            install_synthetic_source(path, chosen=True)
        else:
            shutil.copy2(root / "target/release/screen-host",path/"screen-host")
        source = (root / "macos/PeerVault.swift").read_text()
        if source.count("local.stream.pair.v1") != 1:
            raise RuntimeError("Cannot isolate Mac vault")
        source = source.replace("local.stream.pair.v1",service)
        (path / "PeerVault.swift").write_text(source)
        sp.run(["swiftc",path/"PeerVault.swift","-o",path/"peer-vault"],check=True)
        sp.run(["xcrun","simctl","install",device,root/"target/ios/Build/Products/Debug-iphonesimulator/Stream.app"],check=True)
        probe = VideoProbe(device,bundle)
        env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
        env.update(STREAM_RELIABLE="1",STREAM_UI_VIEW="1",STREAM_LIMIT="4",STREAM_FPS="30")
        host = sp.Popen([exe,"available","127.0.0.1:4343"],env=env,stdin=sp.PIPE,stdout=sp.PIPE,text=True)
        lines = queue.Queue()
        def reader():
            for line in host.stdout:
                if line.split()[:1] and line.split()[0] not in DETAILS: lines.put(line.split())
        threading.Thread(target=reader,daemon=True).start()
        def expect(event):
            data = lines.get(timeout=18)
            if data[0] != event: raise RuntimeError("Expected "+event+", got "+data[0])
            print(event,flush=True)
            return data
        try:
            expect("available")
            probe.reset()
            launch()
            _,ip,code = expect("request")
            if ip!="127.0.0.1" or len(code)!=6 or not code.isdecimal(): raise RuntimeError("Unexpected approval request")
            host.stdin.write("view "+code+"\n");host.stdin.flush()
            expect("view")
            expect("viewing")
            started = time.monotonic()
            expect("view")
            if time.monotonic()-started < 3.5: raise RuntimeError("Capture ended early")
            probe.verify(minimum=90 if sys.argv[2]=="--synthetic" else 1)
            launch()
            expect("viewing")
            time.sleep(1)
            records=json.loads(sp.check_output([exe,"permissions"]))
            if len(records)!=1 or records[0]["profile"]!="View": raise RuntimeError("Expected one view-only record")
            sp.run([exe,"revoke-peer","mac-screen",records[0]["revision"]],check=True)
            expect("available")
            if json.loads(sp.check_output([exe,"permissions"])): raise RuntimeError("Record still present")
            print("OK approved, resumed and revoked")
        finally:
            host.stdin.close()
            try: host.wait(timeout=5)
            except sp.TimeoutExpired: host.kill();host.wait()
            sp.run([path/"peer-vault","delete","host-mac-screen.bin"],check=True)
            sp.run(["xcrun","simctl","launch","--terminate-running-process",device,bundle],
                env=dict(clean_env,SIMCTL_CHILD_STREAM_TEST_CLEAN=service),check=True)
if __name__=="__main__":
    if len(sys.argv)!=3 or sys.argv[2] not in ("--capture","--synthetic"): raise SystemExit("Specify simulator UDID and --synthetic or --capture")
    run()
