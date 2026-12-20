"""Verify live VideoToolbox rate changes and the limited-height profile without saving video."""
import json, os, pathlib, socket, struct, subprocess as sp, sys, time
if sys.argv[1:]!=["--capture"]:
    raise SystemExit("Pass --capture to test the desktop without saving it")
root=pathlib.Path(__file__).resolve().parents[1]
exe=root/"target/Stream.app/Contents/MacOS/screen-host"
env={k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
env.update(STREAM_LIMIT="5",STREAM_ADAPT="1",STREAM_MAX_HEIGHT="720")
parent,child = socket.socketpair()
with parent,child:
    process=sp.Popen([exe,"0","30","8000"],stdin=child,stdout=sp.PIPE,stderr=sp.PIPE,env=env)
    child.close()
    probe=sp.Popen(["ffprobe","-v","error","-f","h264","-count_frames","-show_entries","stream=width,height,codec_name,nb_read_frames","-of","json","pipe:0"],stdin=process.stdout,stdout=sp.PIPE)
    process.stdout.close()
    try:
        for rate in [6400,9000,7200,8000]:
            time.sleep(0.65)
            parent.sendall(struct.pack(">I",rate))
        assert process.wait(timeout=12)==0
        rates=process.stderr.read().decode().splitlines()
        assert [s for s in rates if s.startswith("video_kbps=")]==["video_kbps=6400","video_kbps=7200","video_kbps=8000"],rates
        stream=json.loads(probe.communicate(timeout=4)[0])["streams"][0]
        assert probe.returncode==0 and stream["codec_name"]=="h264" and 0<stream["height"]<=720 and stream["width"]>0
        print(json.dumps(stream), "rates verified")
    except Exception:
        if process.poll() is not None: print(process.stderr.read()[:500])
        raise
    finally:
        for task in (process,probe):
            if task.poll() is None: task.kill();task.wait()
