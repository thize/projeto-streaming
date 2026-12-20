"""Test fixed or rotating guest access with a synthetic source or opt-in capture."""
from synthetic_host import VideoProbe, install_synthetic_source
import os, pathlib, queue, secrets, shutil, subprocess as sp, sys, tempfile, threading, time
if len(sys.argv) not in (3,4) or sys.argv[2] not in ("--capture","--synthetic") or (len(sys.argv)==4 and sys.argv[3]!="--temporary"):
    raise SystemExit("Specify simulator UDID and --synthetic or --capture, optionally --temporary")
device=sys.argv[1]
root=pathlib.Path(__file__).resolve().parents[2]
bundle="local.stream.mobile"
temporary="--temporary" in sys.argv
env={k:v for k,v in os.environ.items() if not k.startswith(("STREAM_", "SIMCTL_CHILD_STREAM_"))}
env.update(STREAM_LIMIT="5",STREAM_RELIABLE="1",STREAM_UI_VIEW="1",STREAM_FPS="30",STREAM_MAX_HEIGHT="720",
           STREAM_GUEST="temporary" if temporary else "fixed")
sp.run(["xcrun","simctl","install",device,root/"target/ios/Build/Products/Debug-iphonesimulator/Stream.app"],check=True)
probe=VideoProbe(device,bundle)
events=queue.Queue()

def read():
    for line in host.stdout: events.put(line.strip())

def expect(label):
    if events.get(timeout=30)!=label: raise RuntimeError("Expected "+label)
    print(label,flush=True)

def rotate():
    password=secrets.token_hex(16)
    host.stdin.write(password+"\n");host.stdin.flush()
    expect("guest")
    return password

def launch(password):
    probe.reset()
    sp.run(["xcrun","simctl","launch","--terminate-running-process",device,bundle,"-hosts","()"],
           check=True,env=dict({k:v for k,v in os.environ.items() if not k.startswith("SIMCTL_CHILD_STREAM_")},SIMCTL_CHILD_STREAM_TEST_TOKEN="pw:"+password,
                               SIMCTL_CHILD_STREAM_AUDIO_PROBE="1"))

def connect(password):
    launch(password)
    expect("guest-active")
    start=time.monotonic()
    expect("guest")
    if time.monotonic()-start<4.5: raise RuntimeError("Media stopped early")
    probe.verify(minimum=90 if sys.argv[2]=="--synthetic" else 1)
    if temporary: expect("expired")

with tempfile.TemporaryDirectory(dir=root/"target") as tmp:
    exe=pathlib.Path(tmp)/"stream"
    shutil.copy2(root/"target/release/stream",exe)
    if sys.argv[2]=="--synthetic":
        install_synthetic_source(exe.parent)
    else:
        shutil.copy2(root/"target/release/screen-host",exe.parent/"screen-host")
        env["STREAM_ADAPT"]="1"
    host=sp.Popen([exe,"available","127.0.0.1:4343"],env=env,stdin=sp.PIPE,stdout=sp.PIPE,text=True)
    threading.Thread(target=read,daemon=True).start()
    try:
        password=rotate()
        connect(password)
        if temporary:
            fresh=rotate()
            launch(password)
            expect("guest-denied")
            expect("guest")
            probe.verify_denied()
            password=fresh
        connect(password)
        print("OK guest rotation and replay refusal" if temporary else "OK reusable guest session")
    finally:
        host.stdin.close()
        try: host.wait(timeout=5)
        except sp.TimeoutExpired: host.kill();host.wait()
        sp.run(["xcrun","simctl","terminate",device,bundle],check=False)
