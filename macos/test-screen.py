"""Local opt-in ScreenCaptureKit test. Never write screen contents or credentials to disk."""
import os, pathlib, subprocess as sp, json, sys
if "--capture" not in sys.argv[1:]:
    raise SystemExit("Use --capture para testar a tela atual em loopback, sem gravação.")
exe = pathlib.Path(__file__).resolve().parents[1] / "target/Stream.app/Contents/MacOS/stream"
env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
env.update(STREAM_LIMIT="6",STREAM_RELIABLE="1",STREAM_UI_VIEW="1",STREAM_FPS="30",STREAM_KBPS="10000")
if "--hevc" in sys.argv:
    env.update(STREAM_ENCODER="hevc_videotoolbox",STREAM_10BIT="1",STREAM_ACCEPT="h264,hevc,10bit")
    if "--hdr" in sys.argv: env.update(STREAM_MAC_HDR="1")
if "--adaptive" in sys.argv: env.update(STREAM_ADAPT="1")
host = sp.Popen([exe,"host","desktop","127.0.0.1:0"],env=env,stdout=sp.PIPE,text=True)
client = None
try:
    address = host.stdout.readline().split()[1]
    token = host.stdout.readline()
    client = sp.Popen([exe,"verify",address],env=env,stdin=sp.PIPE,stdout=sp.PIPE,text=True)
    output, _ = client.communicate(token, timeout=25)
    assert client.returncode == 0 and host.wait(timeout=8) == 0
    stats = json.loads(output)
    assert stats["delivered"] > 0 and stats["lost"] == 0
    print(json.dumps(stats))
finally:
    for p in [client,host]:
        if p is not None and p.poll() is None:
            p.kill()
            p.wait()
