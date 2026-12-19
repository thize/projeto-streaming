"""Correlate process-local capture timers and device-wide video clocks."""
from pathlib import Path
import sys,os,json,subprocess as sp,threading,time,re,statistics
os.chdir(Path(__file__).resolve().parents[1])
base=Path('evidencias/m2/profile')
def collect(mode):
    samples=[]
    smi=sp.Popen(['nvidia-smi','-i','0','--query-gpu=clocks.current.video,clocks.current.graphics,pstate,power.draw',
        '--format=csv,noheader,nounits','-lms','200'],stdout=sp.PIPE,text=True)
    def read():
        for line in smi.stdout:
            video,gfx,state,power=line.strip().split(', ')
            samples.append([time.perf_counter(),int(video),int(gfx),state,float(power)])
    thread=threading.Thread(target=read)
    thread.start()
    try:
        sp.run([sys.executable,'ferramentas/m2-capture.py'],env=dict(os.environ,TEST_PROFILE=mode),check=True,timeout=40)
    finally:
        smi.terminate()
        smi.wait()
        thread.join()
    assert len(samples)>40
    (base/mode/'gpu.json').write_text(json.dumps(samples))
def analyze(mode):
    samples=json.loads((base/mode/'gpu.json').read_text())
    log=(base/mode/'capture.log').read_text()
    frames=[]
    for n,x,y,c,b in re.findall(r'CAP (\d+) ([\d.]+) ([\d.]+) converted=([\d.]+) bytes=(\d+)',log):
        n,x,y,c=int(n),float(x),float(y),float(c)
        t,video,gfx,state,power=min(samples,key=lambda s:abs(s[0]-x))
        assert abs(t-x)<.5
        frames.append((n,video,state,1000*(c-x),1000*(y-c),1000*(y-x),power))
    assert len(frames)>600
    def stats(rows):
        def p(idx,q=.5):
            return round(sorted(r[idx] for r in rows)[int(q*(len(rows)-1))],4)
        return dict(frames=len(rows),video_MHz=p(1),conversion_cpu_ms=p(3),encoder_ms=p(4),
            p50_ms=p(5),p95_ms=p(5,.95),board_watts=p(6))
    return dict(late=stats([f for f in frames if f[0]>400]),by_state={
        state:stats([f for f in frames if f[2]==state]) for state in sorted(set(f[2] for f in frames))})
results={}
for mode in ('static','reopen','dynamic'):
    if '--analyze' not in sys.argv:collect(mode)
    results[mode]=analyze(mode)
    print(mode,results[mode],flush=True)
(base/'summary.json').write_text(json.dumps(results,indent=2))

