"""From a dedicated simulator, enter with the permanent password of a real host.

The host runs on loopback with an isolated Keychain service and generated video. Checks a wrong
password, the first access, the return without a password and a new access after a removal.
Run after mobile/ios/build.sh and cargo build --release -p stream --bin stream.
"""
from synthetic_host import DETAILS, install_synthetic_source, VideoProbe
import json, os, pathlib, queue, shutil, subprocess as sp, sys, tempfile, threading, time, uuid

root = pathlib.Path(__file__).resolve().parents[2]
clean_env = {k:v for k,v in os.environ.items() if not k.startswith(("STREAM_", "SIMCTL_CHILD_STREAM_"))}
bundle = "local.stream.mobile"
service = "local.stream.test." + uuid.uuid4().hex
PASSWORD = "çé 1"


def run(device):
    def launch(password=None):
        env = dict(clean_env,SIMCTL_CHILD_STREAM_TEST_PAIR=service,SIMCTL_CHILD_STREAM_AUDIO_PROBE="1")
        if password: env["SIMCTL_CHILD_STREAM_TEST_TOKEN"] = "hp:" + password
        sp.run(["xcrun","simctl","launch","--terminate-running-process",device,bundle,"-hosts","()"],env=env,check=True)

    with tempfile.TemporaryDirectory(dir=root/"target") as folder:
        path = pathlib.Path(folder)
        exe = path/"stream"
        shutil.copy2(root/"target/release/stream",exe)
        install_synthetic_source(path, chosen=True)
        source = (root/"macos/PeerVault.swift").read_text()
        if source.count("local.stream.pair.v1") != 1: raise RuntimeError("Cannot isolate Mac vault")
        (path/"PeerVault.swift").write_text(source.replace("local.stream.pair.v1",service))
        sp.run(["swiftc",path/"PeerVault.swift","-o",path/"peer-vault"],check=True)
        sp.run(["xcrun","simctl","install",device,root/"target/ios/Build/Products/Debug-iphonesimulator/Stream.app"],check=True)
        probe = VideoProbe(device,bundle)
        env = dict(clean_env,STREAM_RELIABLE="1",STREAM_UI_VIEW="1",STREAM_LIMIT="4",STREAM_FPS="30",STREAM_DEFAULT_GRANT="view")
        host = None
        lines = queue.Queue()

        def reader():
            for line in host.stdout:
                if line.split()[:1] and line.split()[0] not in DETAILS: lines.put(line.split())

        def expect(event):
            data = lines.get(timeout=18)
            if data[0] != event: raise RuntimeError("Expected "+event+", got "+data[0])
            print(event,flush=True)
            return data

        def watch():
            expect("viewing")
            started = time.monotonic()
            expect("view")
            if time.monotonic()-started < 3.5: raise RuntimeError("Capture ended early")
            probe.verify()

        def record():
            records = json.loads(sp.check_output([exe,"permissions"],env=env))
            if len(records)!=1 or records[0]["profile"]!="View": raise RuntimeError("Expected one view-only record")
            return records[0]

        try:
            sp.run([exe,"host-password","set"],input=PASSWORD+"\n",env=env,text=True,check=True)
            host = sp.Popen([exe,"available","127.0.0.1:4343"],env=env,stdin=sp.PIPE,stdout=sp.PIPE,text=True)
            threading.Thread(target=reader,daemon=True).start()
            expect("available")
            probe.reset()
            launch(PASSWORD+"2")
            expect("password-denied")
            expect("available")
            probe.verify_denied()
            launch(PASSWORD)
            expect("password-paired")
            expect("view")
            watch()
            first = record()
            launch()
            watch()
            if record()["revision"] != first["revision"]: raise RuntimeError("The return registered the device again")
            sp.run([exe,"revoke-peer",first["id"],first["revision"]],env=env,check=True)
            expect("available")
            launch(PASSWORD)
            expect("password-paired")
            expect("view")
            watch()
            if record()["revision"] == first["revision"]: raise RuntimeError("Credential was not replaced")
            print("OK wrong password, first access, return and replacement after removal")
        finally:
            if host:
                host.stdin.close()
                try: host.wait(timeout=5)
                except sp.TimeoutExpired: host.kill();host.wait()
            for account in ("host-mac-screen.bin","secret-host-password.bin"):
                sp.run([path/"peer-vault","delete",account],check=True)
            sp.run(["xcrun","simctl","launch","--terminate-running-process",device,bundle],
                env=dict(clean_env,SIMCTL_CHILD_STREAM_TEST_CLEAN=service),check=True)


if __name__=="__main__":
    if len(sys.argv)!=2: raise SystemExit("Specify simulator UDID")
    run(sys.argv[1])
