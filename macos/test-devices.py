"""Test two isolated simulator keychains and a dedicated local host, without recording the screen."""
import json, os, pathlib, queue, shutil, subprocess as sp, sys, tempfile, threading, uuid
root = pathlib.Path(__file__).resolve().parents[1]
bundle = "local.stream.mobile"
service = "local.stream.test." + uuid.uuid4().hex

def sim(device, cleanup=False):
    key = "SIMCTL_CHILD_STREAM_TEST_" + ("CLEAN" if cleanup else "PAIR")
    sp.run(["xcrun","simctl","launch","--terminate-running-process",device,bundle],
           env={**os.environ,key:service},check=True)

def run(folder, devices):
    exe = folder/"stream"
    for name in ["stream","screen-host"]:
        shutil.copy2(root/"target/release"/name,folder/name)
    source = (root/"macos/PeerVault.swift").read_text().replace("local.stream.pair.v1",service)
    (folder/"PeerVault.swift").write_text(source)
    sp.run(["swiftc",folder/"PeerVault.swift","-o",folder/"peer-vault"],check=True)
    def records():
        return json.loads(sp.check_output([exe,"permissions"]))
    def revoke(row):
        sp.run([exe,"revoke-peer",row["id"],row["revision"]],check=True)
    try:
        for index,device in enumerate(devices):
            sp.run(["xcrun","simctl","install",device,root/"target/ios/Build/Products/Debug-iphonesimulator/Stream.app"],check=True)
            env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
            env.update(STREAM_RELIABLE="1",STREAM_UI_VIEW="1",STREAM_LIMIT="4",STREAM_FPS="30",STREAM_MAX_HEIGHT="720",STREAM_ENROLL=str(index))
            host = sp.Popen([exe,"available","127.0.0.1:4343"],env=env,stdin=sp.PIPE,stdout=sp.PIPE,text=True)
            events = queue.Queue()
            def reader(proc, dest):
                for line in proc.stdout:
                    dest.put(line.strip().split())
            threading.Thread(target=reader,args=(host,events),daemon=True).start()
            def expect(event):
                data = events.get(timeout=22)
                if data[0]!=event: raise RuntimeError("Expected "+event+", got "+data[0])
                print(event,flush=True)
                return data
            try:
                expect("available")
                sim(device)
                _,ip,code=expect("request")
                assert ip=="127.0.0.1" and len(code)==6 and code.isdecimal()
                host.stdin.write("view "+code+"\n");host.stdin.flush()
                expect("view");expect("viewing");expect("view")
                assert len(records())==index+1
                if index:
                    sim(devices[0])
                    expect("viewing");expect("view")
                    revoke(next(r for r in records() if r["id"]=="mac-screen"))
                    expect("view")
                    assert len(records())==1
                    sim(devices[0])
                    expect("view") # no viewing event for revoked peer
                    sim(device)
                    expect("viewing")
                    revoke(records()[0])
                    expect("available")
                    print("OK two independent devices and selective revocation")
            finally:
                host.stdin.close()
                try: host.wait(timeout=6)
                except sp.TimeoutExpired: host.kill();host.wait()
    finally:
        for row in records(): revoke(row)
        for device in devices: sim(device,True)

if __name__=="__main__":
    if len(sys.argv)!=4 or sys.argv[3]!="--capture" or sys.argv[1]==sys.argv[2]:
        raise SystemExit("Provide two booted simulator IDs followed by --capture")
    with tempfile.TemporaryDirectory(dir=root/"target") as temp:
        run(pathlib.Path(temp),sys.argv[1:3])
