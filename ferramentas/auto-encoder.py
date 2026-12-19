"""Select a locally measured encoder before host launch. Never relaunch after capture starts."""
import argparse,json,os,subprocess as sp,sys
from pathlib import Path
from encoder import bench,root
p=argparse.ArgumentParser()
p.add_argument('--fps',type=int,choices=[30,60,90,120,144],default=60)
p.add_argument('--size',choices=['1280x720','1920x1080','2560x1440','3440x1440','3840x2160'],default='1920x1080')
p.add_argument('--codec',choices=['h264','hevc','av1'],default='h264')
p.add_argument('--refresh',action='store_true')
p.add_argument('--host',choices=['window','desktop','demo'])
p.add_argument('--bind')
a=p.parse_args()
w,h=map(int,a.size.split('x'))
if a.host and not a.bind:p.error('provide the local address and port using --bind')
tested=[]
winner=None
for codec in dict.fromkeys([a.codec,'h264']):
    for b in ['nvenc','qsv','amf','mf','cpu']:
        if b=='cpu' and codec!='h264':continue
        name=codec+'_'+b if b!='cpu' else 'libx264'
        try:
            r=bench(name,a.fps,w,h,a.refresh,True)
            candidate=dict(encoder=name,p99=r['p99'],budget_ms=r['budget_ms'],approved=r['accepted'],cache=r['checksum'])
            if candidate['approved']:winner=name
            else:candidate['reason']='p99 exceeded frame interval'
        except (OSError,ValueError,RuntimeError,AssertionError,sp.SubprocessError) as e:
            candidate=dict(encoder=name,approved=False,reason=type(e).__name__)
        tested.append(candidate)
        if winner:break
    if winner:break
out=root/'evidencias/m4'
out.mkdir(exist_ok=True,parents=True)
report=dict(fps=a.fps,size=a.size,requested=a.codec,selected=winner,attempts=tested)
(out/f'auto-{a.size}-{a.fps}-{a.codec}.json').write_text(json.dumps(report,indent=2))
print(json.dumps(report),flush=True)
if not winner:sys.exit(2)
if a.host:
    env=dict(os.environ,STREAM_ENCODER=winner,STREAM_FPS=str(a.fps))
    if not winner.endswith('_nvenc'):env['STREAM_RAW']='0'
    exe=root/os.getenv('M4_DIR','target/distribution')/'stream.exe'
    sys.exit(sp.call([exe,'host',a.host,a.bind],env=env))
