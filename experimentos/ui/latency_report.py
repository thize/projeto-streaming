"""Consolidate matched trials. Separates sampled image runs from FPS runs."""
import csv
import os
import json
import re
from pathlib import Path
from statistics import median, mean

root=Path(__file__).resolve().parents[2]
v3=os.environ.get('UI_V3')=='1'
series='v3' if v3 else 'latency'
profiles=('fast','raw') if v3 else ('base','fast')
dest=root/'evidencias'/series
dest.mkdir(parents=True,exist_ok=True)
def load(phase,order):
    records=[]
    for i,mode in enumerate(order.split()):
        for v in profiles:
            folder=root/f'runs/{series}/{phase}/{i:02}-{mode}-{v}'
            r=json.loads((folder/'result.json').read_text())
            assert (r['variant'],r['mode'])==(v,mode)
            assert '1920x1080 client=1920x1080' in r['surface']
            assert r['stats']['bytes'] and r['shown']>0 and len(r['resources'])>=6
            if mode!='solo': assert 'embedded=1920x1080' in r['embed'] and r['updates']>r['seconds']
            if phase=='diagnostic': assert r['marker_ms'] and r['gpu']
            log=(folder/'play.txt').read_text(errors='replace')
            # Host diagnostics and native player share stderr. A Rust log
            # prefix can precede a complete C++ frame record on the same line.
            frames=re.findall(r'AB (\d+) ([\d.]+) (\d+\.\d{6})',log)
            assert [int(f[0]) for f in frames]==list(range(1,len(frames)+1)),folder
            r['shown']=len(frames)
            warm=[(float(d),float(t)) for _,d,t in frames if float(t)-float(frames[0][2])>=2]
            times=[t for _,t in warm]
            delays=sorted(d for d,_ in warm)
            gaps=sorted((b-a)*1000 for a,b in zip(times,times[1:]))
            r['ready_ms']=[round(delays[int(q*(len(delays)-1))],4) for q in (.5,.95,.99)]
            r['fps']=round((len(times)-1)/(times[-1]-times[0]),2)
            r['gap99']=round(gaps[int(.99*(len(gaps)-1))],4)
            counts=re.search(r'decoded=(\d+) presented=(\d+) superseded=(\d+)',log)
            assert tuple(map(int,counts.groups()))==(r['shown']+r['startup']+r['steady'],r['shown'],r['startup']+r['steady'])
            assert 'corrupt' not in log.lower() and 'error while decoding' not in log.lower()
            r['trial']=i
            records.append(r)
    (dest/f'{phase}.json').write_text(json.dumps(records,indent=2))
    return records

def summarize(rows,diag):
    vals=[t for r in diag for t in r['marker_ms']]
    vals.sort()
    p95=vals[int((len(vals)-1)*.95)]
    gpu=[s for r in diag for s in r['gpu']]
    counters={}
    for name in sorted({key for s in gpu for key in s}):
        if name.endswith(('_MiB','_Copy','_3D','_VideoDecode','_VideoEncode')):
            raw=[s[name] for s in gpu if name in s]
            counters[name]=round((median if name.endswith('_MiB') else mean)(raw),4)
    cpu=[mean(x[0] for x in r['resources']) for r in rows]
    mem=[median(x[1] for x in r['resources']) for r in rows]
    return dict(n=len(rows),marker_n=len(vals),marker50=round(median(vals),3),marker95=p95,
        fps=median(r['fps'] for r in rows),gap99=median(r['gap99'] for r in rows),
        ready_ms=[median(r['ready_ms'][i] for r in rows) for i in range(3)],
        cpu_pct_one_core=round(mean(cpu),3),cpu_range=[round(min(cpu),3),round(max(cpu),3)],
        private_MiB=round(median(mem),3),gpu=counters,
        **{key:sum(r[key] for r in rows) for key in ('shown','startup','steady')},
        **{key:sum(r['stats'][key] for r in rows) for key in ('delivered','lost','late','bytes')})

def main():
    rows=load('main','solo rune gpui gpui solo rune rune gpui solo gpui rune rune gpui')
    diag=load('diagnostic','solo gpui rune rune gpui solo')
    summary={}
    for mode in ('solo','gpui','rune','all'):
        summary[mode]={}
        for v in profiles:
            def filt(r):
                return (mode=='all' or mode==r['mode']) and r['variant']==v
            out=summarize(list(filter(filt,rows)),list(filter(filt,diag)))
            summary[mode][v]=out
            print(mode,v,*[out[k] for k in ('marker50','marker95','fps','cpu_pct_one_core','private_MiB','startup','steady','shown')])
    (dest/'summary.json').write_text(json.dumps(summary,indent=2))
    with (dest/'frames.csv').open('w',newline='') as f:
        writer=csv.writer(f)
        writer.writerow(['trial','mode','profile','frame','ready_ms','relative_present_ms'])
        for r in rows:
            i,m,v=r['trial'],r['mode'],r['variant']
            log=(root/f'runs/{series}/main/{i:02}-{m}-{v}/play.txt').read_text(errors='replace')
            frames=re.findall(r'AB (\d+) ([\d.]+) (\d+\.\d{6})',log)
            assert len(frames)==r['shown']
            for n,d,t in frames:
                writer.writerow([i,m,v,n,d,round(1000*(float(t)-float(frames[0][2])),3)])
    if v3:return
    tests=[]
    for label in ('base','push','pes','push+pes','push+pes+direct'):
        r=json.loads((root/f'runs/lat-{label}/0-solo/result.json').read_text())
        tests.append(r)
    (dest/'ablation.json').write_text(json.dumps(tests,indent=2))

if __name__=='__main__': main()

