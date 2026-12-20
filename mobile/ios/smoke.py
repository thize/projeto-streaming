"""Exercise the real native transport with a disposable loopback invitation."""
import csv, os, pathlib, subprocess, sys, time
root = pathlib.Path(__file__).resolve().parents[2]
device = sys.argv[1] if len(sys.argv) > 1 else "booted"
out = root / "runs" / "mobile"
out.mkdir(parents=True, exist_ok=True)
def sim(*args, **kw):
    subprocess.run(["xcrun", "simctl", args[0], device, *args[1:]], check=True, **kw)
sim("install", root / "target/ios/Build/Products/Debug-iphonesimulator/Stream.app")
container=pathlib.Path(subprocess.check_output(["xcrun","simctl","get_app_container",device,"local.stream.mobile","data"],text=True).strip())
probe=container/"Library/Caches/stream-test-pcm"
probe.unlink(missing_ok=True)
energy=probe.with_name("stream-test-energy.csv")
energy.unlink(missing_ok=True)
resumed=probe.with_name("stream-test-resume")
resumed.unlink(missing_ok=True)
video=probe.with_name("stream-test-video")
video.unlink(missing_ok=True)
metal=probe.with_name("stream-test-metal")
metal.unlink(missing_ok=True)
mode = sys.argv[2] if len(sys.argv) > 2 and not sys.argv[2].startswith("--") else "h264"
ipv6="--ipv6" in sys.argv
economy="--economy" in sys.argv
assert mode in ("h264","hevc","fallback")
seconds=36 if "--energy-interval" in sys.argv else 8
if seconds>8 and "--room" in sys.argv:
    raise SystemExit("Periodic sampling requires the local demo host")
settings=dict(os.environ, STREAM_RELIABLE="1", STREAM_SECONDS=str(seconds), STREAM_FPS="60",
              STREAM_ENCODER="libx264" if mode=="h264" else "hevc_videotoolbox")
host = None if "--room" in sys.argv else subprocess.Popen([root / "target/release/stream", "host", "demo", "[::1]:4343" if ipv6 else "127.0.0.1:4343"],
    env=settings, stdout=subprocess.PIPE, text=True)
try:
    if host:
        host.stdout.readline()
        token = host.stdout.readline().strip()
    else:
        token = sys.stdin.readline().strip()
    assert "." in token
    subprocess.run(["xcrun","simctl","launch","--terminate-running-process",device,"local.stream.mobile","-economy","YES" if economy else "NO"],check=True, env=dict(os.environ, SIMCTL_CHILD_STREAM_TEST_TOKEN=token,SIMCTL_CHILD_STREAM_TEST_IPV6="1" if ipv6 else "0",SIMCTL_CHILD_STREAM_AUDIO_PROBE="1",SIMCTL_CHILD_STREAM_TEST_PAUSE="1",SIMCTL_CHILD_STREAM_TEST_ENERGY="csv" if host else "0",SIMCTL_CHILD_STREAM_TEST_HEVC="0" if mode=="fallback" else "1"))
    for i in range(2):
        time.sleep(3)
        sim("io", "screenshot", out / f"{device}-{i}.png")
    if host:
        assert host.wait(timeout=seconds+7) == 0
    else:
        for _ in range(100):
            if probe.exists(): break
            time.sleep(.1)
    time.sleep(1)
    sim("io", "screenshot", out / f"{device}-end.png")
    codec,frames=video.read_text().split()
    print(mode,codec,frames,"frames decoded")
    assert codec == ("HEVC" if mode=="hevc" else "H264") and int(frames)>=seconds*54
    video.unlink()
    submitted,completed,errors,skipped,rate=map(int,metal.read_text().split())
    print("Metal submitted, completed, errors, repeats skipped",submitted,completed,errors,skipped)
    assert submitted>=completed>0 and errors==0
    print("Metal display limit",rate)
    assert rate in (15,30,60) and (not economy or rate <= 30)
    metal.unlink()
    received,queued,signal=map(int,probe.read_text().split())
    print("Decoded, scheduled and non-silent PCM",received,queued,signal)
    assert received==seconds*48000 and received>=queued
    assert signal>=(seconds-1)*48000 and queued>=signal
    assert resumed.read_text()=="ok"
    print("Local pause, interruption, unplug and manual resume passed")
    if host:
        rows=list(csv.DictReader(energy.read_text().splitlines()))
        profile="economy" if economy else "auto"
        assert len(rows)>=2 and all(r["platform"]=="ios" and r["profile"]==profile for r in rows)
        assert rows[0]["frames"]=="0" and rows[0]["elapsed_s"]=="0.000"
        assert 0 < int(rows[-1]["frames"]) <= min(int(frames), submitted) and float(rows[-1]["elapsed_s"])>0
        assert int(rows[-1]["interruptions"])>=2
        if seconds>8:
            assert len(rows)>=3 and 29 <= float(rows[1]["elapsed_s"]) < 35
            assert 0 < int(rows[1]["frames"]) < int(rows[-1]["frames"])
            assert float(rows[-1]["elapsed_s"]) > float(rows[1]["elapsed_s"])
        suffix="-interval" if seconds>8 else ""
        (out / f"{device}-{profile}-energy{suffix}.csv").write_bytes(energy.read_bytes())
        print("Session energy CSV",profile,len(rows),"samples",rows[-1]["frames"],"unique Metal frames")
        energy.unlink()
    resumed.unlink()
    probe.unlink()
finally:
    if host and host.poll() is None:
        host.terminate()
        host.wait()
