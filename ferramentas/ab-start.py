"""Alternating loopback comparison. Only synthetic testsrc2, no real screen or mic."""
import psutil,statistics,os,json,re,subprocess as sp,sys,time,hashlib
from pathlib import Path
os.chdir(Path(__file__).resolve().parents[1])
sys.path.insert(0,'experimentos/ui')
from gpu import Engines
out=Path('evidencias/desktop/startup.json')
versions={'before':Path(sys.argv[1]),'after':Path(sys.argv[2])}
import ctypes as ct
from ctypes import wintypes as wt
kernel=ct.WinDLL('kernel32',use_last_error=True)
kernel.OpenProcess.argtypes=[wt.DWORD,wt.BOOL,wt.DWORD]
kernel.OpenProcess.restype=wt.HANDLE
kernel.QueryProcessCycleTime.argtypes=[wt.HANDLE,ct.POINTER(ct.c_ulonglong)]
kernel.CloseHandle.argtypes=[wt.HANDLE]
def cycles(pid):
    h=kernel.OpenProcess(0x1000,False,pid)
    if not h:raise ct.WinError(ct.get_last_error())
    try:
        v=ct.c_ulonglong()
        if not kernel.QueryProcessCycleTime(h,ct.byref(v)):raise ct.WinError(ct.get_last_error())
        return v.value
    finally:kernel.CloseHandle(h)
rows=[]
def trial(which):
    exe=versions[which]/'stream.exe'
    env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
    env.update(STREAM_NATIVE='1',STREAM_LISTEN='1',STREAM_RELIABLE='1',STREAM_SECONDS='6')
    start=time.monotonic()
    jobs=[]
    samples=[]
    gpu=Engines()
    try:
        def spawn(*args):
            p=sp.Popen([exe,*args],env=env,stdin=sp.PIPE,stdout=sp.PIPE,stderr=sp.PIPE)
            jobs.append(p)
            return p
        host=spawn('host','demo','127.0.0.1:0')
        ip=re.match(rb'Host (127\.0\.0\.1:\d+) ',host.stdout.readline())[1].decode()
        client=spawn('play',ip)
        client.stdin.write(host.stdout.readline());client.stdin.close()
        while client.poll() is None:
            elapsed=time.monotonic()-start
            if elapsed>16:raise TimeoutError()
            procs={}
            for role,p in [('host',host),('client',client)]:
                try:
                    root=psutil.Process(p.pid)
                    for proc in [root,*root.children(recursive=True)]:procs[proc]=role
                except psutil.NoSuchProcess:pass
            if len(procs)==4 and .75<elapsed<5.3:
                try:
                    metrics=gpu.read({p.pid:'total' for p in procs})
                    metrics.update(t=elapsed,cycles=sum(cycles(p.pid) for p in procs),cpu=sum(sum(p.cpu_times()[:2]) for p in procs),
                        ram=sum(p.memory_info().private for p in procs)/2**20)
                    samples.append(metrics)
                except psutil.NoSuchProcess:pass
            time.sleep(.25)
        assert client.returncode==0 and host.wait(5)==0
        log=client.stderr.read().decode(errors='replace')
        stats=json.loads(client.stdout.read())
        assert len(samples)>=6 and not stats['lost']
        def value(key):
            return float(re.search(r'\b'+key+r'=([\d.]+)',log)[1])
        row={k:value(k) for k in ['startup_drops','steady_drops','decoded','presented','p95','underruns','overflow_blocks']}
        row.update(which=which,sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
            dll_sha256=hashlib.sha256((exe.parent/'native/stream_video.dll').read_bytes()).hexdigest(),
            cpu_cores=round((samples[-1]['cpu']-samples[0]['cpu'])/(samples[-1]['t']-samples[0]['t']),4),
            gcycles_s=round((samples[-1]['cycles']-samples[0]['cycles'])/1e9/(samples[-1]['t']-samples[0]['t']),4),
            packets_lost=stats['lost'])
        for k in set().union(*samples)-{'t','cpu','cycles'}:
            row[k]=round(statistics.mean(v.get(k,0) for v in samples[1:]),4)
        return row
    finally:
        gpu.close()
        for p in jobs:
            if p.poll() is None:p.kill()
            p.wait()
for version in ('before','after','after','before','before','after'):
    result=trial(version)
    rows.append(result)
    print({k:v for k,v in result.items() if 'sha256' not in k},flush=True)
    out.write_text(json.dumps(rows,indent=2))
