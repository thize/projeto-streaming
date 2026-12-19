"""Matched 60 Hz engine comparison with independent marker and resource runs."""
import csv,json,re
import os
from statistics import median,mean
from pathlib import Path

root=Path(__file__).resolve().parents[2]
series='engine-ready' if os.getenv('READY_TEST') else 'engine'
dest=root/'evidencias'/series
dest.mkdir(exist_ok=True,parents=True)
def distribution(a):
    a=sorted(a)
    return [round(median(a),4),round(a[int(.95*(len(a)-1))],4)] if a else []
def load(p):
    r=json.loads(p.read_text())
    scene=(p.parent/'scene.txt').read_text(errors='replace')
    play=(p.parent/'play.txt').read_text(errors='replace')
    frames=re.findall(r'FRAME ([\d.]+) ([\d.]+) (\d+)',scene)
    assert frames and r['surface'].find('1920x1080 client=1920x1080')>=0
    if 'sdk' in r['variant']:
        assert 'nvenc_api=12.0' in scene
        assert 'engine_frames=' in (p.parent/'host.txt').read_text()
    counts=re.search(r'decoded=(\d+) presented=(\d+) superseded=(\d+)',play)
    r['shown']=int(counts[2])
    assert r['shown']+r['startup']+r['steady']==int(counts[1])
    times=[float(t) for t,_,_ in frames]
    r['scene_skips']=int(frames[-1][-1])
    r['scene_rate']=round((len(times)-1)/(times[-1]-times[0]),3)
    r['submit_ms']=[float(t) for _,t,_ in frames if float(t)>.01]
    render=list(map(float,re.findall(r'RENDER ([\d.]+)',scene)))
    starts=r.get('marker_start',[])
    changes=r.get('marker_ms',[])
    assert len(render)>=len(changes)
    r['command_to_render']=[round((t-a)*1000,4) for t,a in zip(render,starts,strict=False)][:len(changes)]
    r['render_to_detect']=[round(ms-w,4) for w,ms in zip(r['command_to_render'],changes)]
    assert all(x>=0 for x in r['render_to_detect'])
    return r
def gpu(runs):
    # Sum per-process readings from the same GPU engine for each sampling instant.
    values={}
    for r in runs:
        for row in r['gpu']:
            for engine in ('MiB','3D','Copy','VideoDecode','VideoEncode'):
                v=[n for k,n in row.items() if k.endswith('_'+engine)]
                if v:values.setdefault(engine,[]).append(sum(v))
    return {k:round(mean(v),4) for k,v in values.items()}
def summarize(records):
    markers=records['marker']
    performance=records['performance']
    solo=records.get('solo',[])
    out={k:distribution([t for r in markers for t in r[k]]) for k in ('marker_ms','command_to_render','render_to_detect')}
    out.update(cpu=round(mean(mean(x[0] for x in r['resources']) for r in performance),3),
        private=round(median(median(x[1] for x in r['resources']) for r in performance),2),
        gpu=gpu(markers),solo=distribution(solo[0]['marker_ms']) if solo else None,submit=distribution([v for r in performance for v in r['submit_ms']]),
        first_ms=distribution([r['startup_ms'] for r in performance if 'startup_ms' in r]),
        fps=median(r['fps'] for r in performance),scene_fps=median(r['scene_rate'] for r in performance),
        gap99=median(r['gap99'] for r in performance),
        samples=sum(len(r['marker_ms']) for r in markers),lost=sum(r['stats']['lost'] for r in performance))
    for k in ('startup','steady','shown','scene_skips'):out[k]=sum(r[k] for r in performance)
    return out

if __name__=='__main__':
    results={}
    for phase in (['marker','performance','solo'] if series=='engine' else ['marker','performance']):
        paths=sorted((root/'runs'/series/phase).glob('*/result.json'))
        data=[load(p) for p in paths if 'incomplete' not in str(p)]
        assert len(data)==(3 if phase=='solo' else 9)
        results[phase]=data
    summary={}
    for profile in ('fast','raw','raw+sdk' if series=='engine' else 'raw+sdk+ready'):
        summary[profile]=summarize({k:[r for r in v if r['variant']==profile] for k,v in results.items()})
        print(profile,summary[profile])
    (dest/'summary.json').write_text(json.dumps(summary,indent=2))
    (dest/'trials.json').write_text(json.dumps(results,indent=2))
    with (dest/'phase.csv').open('w',newline='') as f:
        w=csv.writer(f)
        w.writerow(['experiment','lead_ms','samples','median_ms','p95_ms'])
        for label in ('lead','phase','blt'):
            for p in sorted((root/'runs').glob(label+'-*/0-gpui/result.json')):
                a=json.loads(p.read_text())['marker_ms']
                w.writerow([label,p.parent.parent.name.split('-')[1],len(a),*distribution(a)])

