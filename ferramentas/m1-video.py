"""Local RAW1 H.264 fixture. No desktop capture, microphone or network."""
import hashlib,json,os,platform,re,struct,subprocess as sp,sys,time,threading
from pathlib import Path
import psutil
os.chdir(Path(__file__).resolve().parents[1])
seconds=int(sys.argv[1]) if len(sys.argv)>1 else 1801
assert 1<=seconds<=7200
exe=Path(os.getenv('M1_DIR','target/m1'))/'stream.exe'
out=Path('evidencias/m1')/('video-'+str(seconds))
out.mkdir(exist_ok=True,parents=True)
fixture=Path('target/m1-pattern.h264')
sp.run(['ffmpeg','-loglevel','error','-y','-f','lavfi','-i',
        'testsrc2=size=1920x1080:rate=60,drawbox=x=840:y=420:w=240:h=240:color=white:t=fill:enable=lt(n\\,4)',
        '-frames:v','120','-c:v','libx264','-threads','4','-preset','ultrafast','-crf','22','-bf','0','-g','120','-f','h264',fixture],check=True)
data=fixture.read_bytes()
sizes=json.loads(sp.check_output(['ffprobe','-loglevel','error','-show_packets','-show_entries','packet=size,pos','-of','json',fixture]))['packets']
frames=[struct.pack('<I',int(p['size']))+data[int(p['pos']):int(p['pos'])+int(p['size'])] for p in sizes]
assert len(frames)==120
env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
env.update(STREAM_RAW_INPUT='1',STREAM_READY_PIPE='1',STREAM_OVERLAY='1')
sha=lambda p:hashlib.sha256(p.read_bytes()).hexdigest()
result=dict(requested_s=seconds,fixture_sha256=sha(fixture),player_sha256=sha(exe),
            bridge_sha256=sha(exe.parent/'native/stream_video.dll'),system=platform.platform(),
            cpu=platform.processor(),logical_cores=psutil.cpu_count(),ram_bytes=psutil.virtual_memory().total)
log=out/'video.log'
summary=out/'report.json'
stop=threading.Event()
def sample():
    with (out/'memory.csv').open('w') as f:
        print('elapsed,rss_bytes,private_bytes,handles,cpu_seconds,available_system_bytes',file=f)
        while not stop.is_set():
            try:
                m=proc.memory_info()
                cpu=proc.cpu_times()
                print(round(time.perf_counter()-begin,3),m.rss,m.private,proc.num_handles(),
                      round(cpu.user+cpu.system,4),psutil.virtual_memory().available,sep=',',file=f,flush=True)
            except psutil.NoSuchProcess:return
            stop.wait(1)
with log.open('wb') as sink:
    p=sp.Popen([exe,'native-sink'],stdin=sp.PIPE,stdout=sp.PIPE,stderr=sink,env=env)
    try:
        assert p.stdout.read(1)==b'R'
        p.stdin.write(b'\x01')
        proc=psutil.Process(p.pid)
        begin=time.perf_counter()
        t=threading.Thread(target=sample,daemon=True)
        t.start()
        for i in range(seconds*60):
            p.stdin.write(frames[i%120])
            p.stdin.flush()
            time.sleep(max(0,begin+(i+1)/60-time.perf_counter()))
        p.stdin.close()
        result.update(sent=i+1,duration_s=time.perf_counter()-begin,exit=p.wait(10))
        stop.set()
        t.join()
        assert result['exit']==0
    except BaseException as e:
        stop.set()
        if p.poll() is None:p.kill()
        result.update(failure=type(e).__name__,exit=p.wait())
        summary.write_text(json.dumps(result,indent=2))
        raise
s=log.read_text(encoding='utf8',errors='replace')
result['histograms']={k:list(map(int,v.split(','))) for k,v in re.findall(r'histogram=(\w+) bins=([\d,]+)',s)}
result['upper_us']=re.search('upper_us=(.*)',s)[1].split(',')
for key in ['adapter','display','surface']:
    result[key]=re.search('^'+key+'=(.*)',s,re.M)[1]
for key in ['decoded','presented','superseded','startup_drops','steady_drops','dxgi_timeouts','overlay']:
    result[key]=int(re.search(r'\b'+key+r'=(\d+)',s)[1])
result['occluded']=int(re.findall(r'occluded=(\d+)',s)[-1])
result['dwm_hz']=float(re.search(r'dwm_hz=([\d.]+)',s)[1])
samples=[list(map(float,x.split(','))) for x in (out/'memory.csv').read_text().splitlines()[1:]]
for idx,key in [(1,'rss_bytes'),(2,'private_bytes'),(3,'handles')]:
    v=[int(row[idx]) for row in samples]
    result[key]=dict(first=v[0],peak=max(v),last=v[-1])
result['cpu_pct_one_core']=round(samples[-1][4]*100/result['duration_s'],3)
result['unaccounted']=result['sent']-result['decoded']
summary.write_text(json.dumps(result,indent=2))
print(result['duration_s'],result['presented'],result['steady_drops'],result['dwm_hz'])
assert result['decoded']==result['sent']==result['presented']+result['superseded']
assert result['overlay'] and len(result['histograms'])==6
assert all(sum(v)==result['presented'] for k,v in result['histograms'].items() if k not in ['decode','dxgi_wait'])

