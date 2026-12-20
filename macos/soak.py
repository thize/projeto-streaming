"""Measure a synthetic QUIC stream locally without capturing desktop or microphone."""
import fcntl, signal, argparse, hashlib, json, os, pathlib, subprocess as sp, time
parser=argparse.ArgumentParser()
parser.add_argument("--seconds",type=int,default=120)
parser.add_argument("--fps",type=int,default=30,choices=[30,60,120])
parser.add_argument("--bundle",type=pathlib.Path,default=pathlib.Path("target/Stream.app"))
args=parser.parse_args()
if not 5<=args.seconds<=259200: parser.error("5 to 259200 seconds")
exe=args.bundle.resolve()/"Contents/MacOS/stream"
out=pathlib.Path("runs/mac")/f"soak-{args.seconds}-{args.fps}"
out.mkdir(parents=True,exist_ok=True)
lock=(out/".lock").open("a")
try: fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
except BlockingIOError: parser.error("An identical soak is already running")
env={k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
env.update(STREAM_SECONDS=str(args.seconds),STREAM_FPS=str(args.fps),STREAM_RELIABLE="1",STREAM_UI_VIEW="1")
jobs=[]
def interrupted(signum, frame):
    raise SystemExit(128+signum)
signal.signal(signal.SIGTERM, interrupted)
for name in ("result.json","failure.json"):
    (out/name).unlink(missing_ok=True)
start=time.monotonic()
samples=[]
digest=None
interval=1 if args.seconds<600 else 10
def snapshot():
    return dict(sha256=digest, seconds=args.seconds, fps=args.fps,
                elapsed=round(time.monotonic()-start,2),peak_rss_bytes=max(samples,default=0),samples=len(samples))
def launch(*cmd):
    with (out/(cmd[0]+".log")).open("w") as log:
        proc=sp.Popen([exe,*cmd],env=env,stdin=sp.PIPE,stdout=sp.PIPE,stderr=log,text=True)
        jobs.append(proc)
        return proc
def rss():
    processes=[list(map(int,row.split())) for row in sp.check_output(["ps","-axo","pid=,ppid=,rss="],text=True).splitlines() if row.strip()]
    ids={job.pid for job in jobs}
    for _ in range(4): ids.update(pid for pid,parent,_ in processes if parent in ids)
    return sum(size for pid,_,size in processes if pid in ids)*1024
try:
    digest=hashlib.sha256(exe.read_bytes()).hexdigest()
    host=launch("host","demo","127.0.0.1:0")
    address=host.stdout.readline().split()[1]
    assert address.startswith("127.0.0.1:")
    viewer=launch("verify",address)
    viewer.stdin.write(host.stdout.readline());viewer.stdin.close()
    start=time.monotonic()
    with (out/"memory.csv").open("w") as log:
        print("seconds,rss_bytes,load_1m,sample_gap_s",file=log)
        previous=0
        while viewer.poll() is None:
            elapsed=time.monotonic()-start
            if elapsed>args.seconds+40: raise TimeoutError()
            samples.append(rss())
            print(round(elapsed,2),samples[-1],round(os.getloadavg()[0],2),round(elapsed-previous,2),sep=",",file=log,flush=True)
            previous=elapsed
            time.sleep(interval)
    assert viewer.returncode==0 and host.wait(timeout=12)==0
    stats=json.loads(viewer.stdout.read())
    result=dict(snapshot(),stats=stats)
    assert stats["delivered"]>0 and stats["lost"]==0 and result["elapsed"]>=args.seconds-1
    (out/"result.json").write_text(json.dumps(result,indent=2))
    print(result)
except BaseException as error:
    # Error messages and command arguments may contain an invitation.
    failure=dict(snapshot(),error=type(error).__name__,exit_codes=[job.poll() for job in jobs],
                 load_1m=round(os.getloadavg()[0],2))
    (out/"failure.json").write_text(json.dumps(failure,indent=2))
    raise
finally:
    for job in jobs:
        if job.poll() is None: job.terminate()
        try: job.wait(timeout=3)
        except sp.TimeoutExpired:
            job.kill()
            job.wait()
