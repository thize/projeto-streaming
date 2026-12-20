"""Run against a stock arm64 emulator. Pass its serial first.
For direct demos on a host with event 24, pass --expect-target 6000 (kbps).
"""
import json, os, pathlib, re, subprocess, sys, time, select
from audio_metrics import audio_metrics


def video_metrics(line):
    """Only the video fixture line, since Oboe also reports queueDrops."""
    record = dict(re.findall(r"(\w+)=([^\s]+)", line[line.index("Video="):]))
    if "waitingDrops" not in record and "waitDrops" in record:
        record["waitingDrops"] = record["waitDrops"]
    metrics = {key: record[key] for key in ("Video", "mode", "requested") if key in record}
    for key in ("frames", "queueDrops", "peak", "waitMs", "overflowMs", "configureMs",
                "switches", "resumed", "limit", "limited", "waitingDrops", "rescuedKeys"):
        if key in record:
            metrics[key] = int(record[key])
    # Old APKs do not expose recovery counters. Do not invent zero samples.
    if "queueDrops" in metrics:
        for key in ("waitingDrops", "rescuedKeys"):
            if key in metrics:
                assert 0 <= metrics[key] <= metrics["queueDrops"], metrics
    return metrics



def check_target(logs, expected):
    targets = re.findall(r"SessionTarget=([0-9]{3,6}) (initial|congestion|stable)\s*$", logs, re.M)
    if targets:
        print("Session bitrate targets", targets)
    if expected is not None:
        assert targets and targets[0] == (str(expected), "initial"), (expected, targets)


expected_target = None
host_env = os.environ.copy()
if "--expect-target" in sys.argv and "--room" not in sys.argv:
    try:
        expected_target = int(sys.argv[sys.argv.index("--expect-target")+1])
        if not 500 <= expected_target <= 100000:
            raise ValueError
    except (IndexError, ValueError):
        raise SystemExit("--expect-target requires 500..100000 kbps")
    host_env.update(STREAM_KBPS=str(expected_target), STREAM_MAX_KBPS="0")

root = pathlib.Path(__file__).resolve().parents[2]
out = root / "runs/mobile"
out.mkdir(parents=True, exist_ok=True)
economy = "--economy" in sys.argv
room_ticket = sys.stdin.readline().strip() if "--room" in sys.argv else None
from test_lock import reserve
reservation = reserve()
serial = sys.argv[1] if len(sys.argv)>1 else "emulator-5554"
def adb(*args, **kw):
    return subprocess.run(["adb","-s",serial,*args],check=True, **kw)
package = "local.stream.mobile"
def check_focus():
    windows=adb("shell","dumpsys","window",capture_output=True,text=True).stdout
    focused=next((line for line in windows.splitlines() if "mCurrentFocus=" in line),"")
    assert package in focused and "Application Not Responding" not in focused, "Emulator lost focus during playback"

adb("shell","am","force-stop",package)
if "--installed" not in sys.argv:
    adb("install","-r",root / "mobile/android/app/build/outputs/apk/debug/app-debug.apk")
adb("shell","am","force-stop",package)
host = None if "--room" in sys.argv else subprocess.Popen([root/"target/release/stream","host","demo","127.0.0.1:4343"],
    env=dict(host_env,STREAM_ENCODER="hevc_videotoolbox" if "--hevc" in sys.argv else "libx264",STREAM_RELIABLE="1",STREAM_UI_VIEW="1",STREAM_SECONDS="10",STREAM_FPS="60" if economy else "30"),stdout=subprocess.PIPE,text=True)
try:
    if host:
        host.stdout.readline()
        token = host.stdout.readline().strip()
    else:
        token = room_ticket
    assert "." in token
    adb("shell","run-as",package,"mkdir","-p","cache")
    adb("shell","run-as",package,"tee","cache/loopback",input=token.encode(),stdout=subprocess.DEVNULL)
    adb("shell","am","start","-n",package+"/local.stream.MainActivity","--ez","normalDecoder",str("--normal-decoder" in sys.argv).lower(),
        "--ez","audioTrack",str("--audio-track" in sys.argv).lower(),
        "--ez","economy",str(economy).lower(),
        "--ez","replaceSurface",str("--replace-surface" in sys.argv).lower())
    if host:
        assert select.select([host.stdout],[],[],30)[0], "No connection from emulator"
        assert host.stdout.readline().strip() == "connecting"
    for _ in range(50):
        pid = subprocess.run(["adb","-s",serial,"shell","pidof",package],capture_output=True,text=True).stdout.strip()
        if pid.isdigit(): break
        time.sleep(.1)
    assert pid.isdigit()
    for phase in ["first","video","end"]:
        time.sleep(5 if phase=="end" else 3)
        if phase=="video":
            check_focus()
        if "--no-screenshots" in sys.argv: continue
        with (out/f"android-{phase}.png").open("wb") as f:
            adb("exec-out","screencap","-p",stdout=f)
    if host: assert host.wait(timeout=12) == 0
    for _ in range(40):
        logs=adb("logcat","-d","--pid="+pid,"-s","StreamAudio:I",capture_output=True,text=True).stdout
        if "Received PCM=" in logs: break
        time.sleep(.1)
    for line in logs.splitlines():
        if "Video=" in line:
            print(line[line.index("Video="):])
            print("Video metrics", json.dumps(video_metrics(line), sort_keys=True))
        for prefix in ("Oboe frames=", "Hidden video=", "Received PCM="):
            if prefix in line:
                print(line[line.index(prefix):])
    audio = audio_metrics(logs)
    if audio is not None:
        print("Audio metrics", json.dumps(audio, sort_keys=True))
    check_target(logs, expected_target)
    modes=re.findall(r"mode=(\w+) requested=(\w+) switches=(\d+) resumed=(\d+)",logs)
    mode,requested,switches,resumed=modes[-1]
    if "--normal-decoder" in sys.argv:
        assert (mode,requested)==("normal","false")
    else:
        assert requested=="true" and mode in ("low","fallback","unsupported")
    if "--replace-surface" in sys.argv:
        assert int(switches)==1 and int(resumed)>=180,modes
    videos=re.findall(r"Video=(\S+) frames=(\d+)",logs)
    print("MediaCodec decoded frames",videos)
    print("Video queue drops",re.findall(r"Video=\S+ frames=\d+ queueDrops=(\d+)",logs))
    assert videos and videos[-1][0]==("HEVC" if "--hevc" in sys.argv else "H.264")
    rendered = int(videos[-1][1])
    limit,limited = map(int,re.findall(r"limit=(\d+) limited=(\d+)",logs)[-1])
    if economy:
        assert limit == 30 and 210 <= rendered <= 310 and limited > 0 and rendered+limited>=540
    else:
        assert rendered >= 270
    received=re.findall(r"Received PCM=(\d+) signal=(\d+)",logs)
    assert received and int(received[-1][0])==480000 and int(received[-1][1])>470000,received
    print("Decoded PCM and signal",received[-1])
    backend="AudioTrack" if "--audio-track" in sys.argv else "Oboe"
    frames=re.findall(backend+r" frames=(\d+)",logs)
    assert frames and int(frames[-1])>432000,f"Insufficient PCM accepted by {backend}: {frames}"
    print("Silent PCM frames accepted by",backend,frames[-1])
finally:
    if host and host.poll() is None:
        host.terminate()
        host.wait()
