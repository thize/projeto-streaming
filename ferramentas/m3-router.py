"""Isolated loopback only. Exercise real QUIC without touching routes or user adapters."""
from pathlib import Path
import heapq,os,subprocess as sp,tempfile,socket,time,random,select,re,json,sys
os.chdir(Path(__file__).resolve().parents[1])
out=Path('evidencias/m3')
out.mkdir(exist_ok=True,parents=True)
exe=Path(os.getenv('M3_DIR','target/debug'))/'stream.exe'
seed=42
rng=random.Random(seed)
latency_ms,jitter_ms,rate_kbps,drop_pct=map(int,sys.argv[1:] or (2,0,20000,0))
assert 0<=latency_ms<=500 and 0<=jitter_ms<=100 and 500<=rate_kbps<=100000 and 0<=drop_pct<=30
jobs=[]
def spawn(*args,err=sp.DEVNULL):
    p=sp.Popen([exe,*args],stdin=sp.PIPE,stdout=sp.PIPE,stderr=err,env=env,text=True)
    jobs.append(p)
    return p
def send(p,s):
    p.stdin.write(s+'\n');p.stdin.flush()
with tempfile.TemporaryDirectory(dir='target') as tmp, socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as sock, (out/'client.log').open('w') as cl,(out/'host.log').open('w') as hl:
    env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
    env.update(LOCALAPPDATA=str(Path(tmp).resolve()),STREAM_RESUME='1',STREAM_SECONDS='6',STREAM_RTP='1',STREAM_FEC='auto')
    sock.bind(('127.0.0.1',0))
    try:
        agent=spawn('agent','127.0.0.1:0',err=hl)
        send(agent,'pair test view')
        invite=agent.stdout.readline().split()[1]
        imp=spawn('pair-import','pc')
        send(imp,invite)
        assert imp.wait(5)==0
        send(agent,'serve test demo')
        server=('127.0.0.1',int(re.fullmatch(r'Paired 127\.0\.0\.1:(\d+) / demo',agent.stdout.readline().strip())[1]))
        p=spawn('paired-verify',f'127.0.0.1:{sock.getsockname()[1]}','pc',err=cl)
        client=None
        queue=[]
        tail=[0.,0.]
        start=time.perf_counter()
        serial=skipped=0
        restored=None
        while p.poll() is None:
            now=time.perf_counter()-start
            if now>45:raise TimeoutError('resume')
            while queue and queue[0][0]<=now:
                _,_,packet,dst=heapq.heappop(queue)
                if 2<=now<12:skipped+=1;continue
                sock.sendto(packet,dst)
                if now>=12 and restored is None and len(packet)>900 and dst==client:restored=now
            wait=max(0,min(.01,queue[0][0]-now)) if queue else .01
            if not select.select([sock],[],[],wait)[0]:continue
            buf,addr=sock.recvfrom(65536)
            if addr[0]!='127.0.0.1':continue
            now=time.perf_counter()-start
            if 2<=now<12:skipped+=1;continue
            if addr!=server:client=addr
            dst=server if addr!=server else client
            if not dst or rng.randrange(100)<drop_pct:continue
            direction=int(addr==server)
            tail[direction]=max(now,tail[direction])+len(buf)*8/(rate_kbps*1000)
            arrival=tail[direction]+(latency_ms/2+rng.uniform(0,jitter_ms))/1000
            serial+=1
            if len(queue)<1024:heapq.heappush(queue,(arrival,serial,buf,dst))
        assert p.returncode==0 and skipped>0 and restored
        stats=json.loads(p.stdout.read())
        assert stats['delivered']>0
        send(agent,'quit')
        agent.wait(5)
        cl.flush();hl.flush()
        result=dict(seed=seed,rtt_ms=latency_ms,jitter_ms=jitter_ms,rate_kbps=rate_kbps,drop_pct=drop_pct,
                    blackout_s=10,discarded=skipped,first_large_datagram_s=round(restored-12,3),
                    generations=re.findall(r'host_generation=(\d+)',(out/'host.log').read_text(errors='replace')),
                    stats=stats)
        assert len(result['generations'])>=2
        (out/'resume.json').write_text(json.dumps(result,indent=2))
        print(result)
    finally:
        for job in jobs:
            if job.poll() is None:job.kill()
            job.wait()

