"""Aggregate raw results without mixing instrumented pixel reads into timing tests."""
import csv
import json
import re
from pathlib import Path
from statistics import median, mean

root=Path(__file__).resolve().parents[2]
dest=root/'evidencias'/'ui-ab'
dest.mkdir(parents=True,exist_ok=True)

def load(folder,expected):
    files=sorted((root/'runs'/folder).glob('*/result.json'),key=lambda p:int(p.parent.name.split('-')[0]))
    assert len(files)==len(expected),files
    records=[]
    for file,mode in zip(files,expected):
        r=json.loads(file.read_text())
        assert mode==r['mode'] and '1920x1080 client=1920x1080' in r['surface']
        assert r['stats']['bytes'] and r['shown']>0
        if mode!='solo':
            assert r['updates']>r['seconds'] and 'embedded=1920x1080' in r['embed']
        records.append(r)
    (dest/(folder+'.json')).write_text(json.dumps(records,indent=2))
    return records

def aggregate(rows,mode):
    rr=[r for r in rows if r['mode']==mode]
    totals={key:sum(r[key] for r in rr) for key in ('shown','startup','steady')}
    totals.update({key:sum(r['stats'][key] for r in rr) for key in ('delivered','bytes','lost','late')})
    metrics={key:median(r[key] for r in rr) for key in ('fps','gap99','cpu','private') if key in rr[0]}
    ready=[median(r['ready_ms'][i] for r in rr) for i in range(3)]
    return dict(n=len(rr),totals=totals,median=metrics,ready_ms=ready)

def write_timings(live):
    with (dest/'frames.csv').open('w',newline='') as f:
        writer=csv.writer(f)
        writer.writerow(['trial','mode','frame','ready_ms','relative_present_ms'])
        for i,r in enumerate(live):
            mode=r['mode']
            log=(root/'runs'/'ui-full'/f'{i}-{mode}'/'play.txt').read_text(errors='replace')
            frames=re.findall(r'^AB (\d+) ([\d.]+) ([\d.]+)',log,re.M)
            assert len(frames)==r['shown']
            for n,d,t in frames:
                writer.writerow([i,mode,n,d,round(1000*(float(t)-float(frames[0][2])),3)])

def diagnostics(rows,mode):
    rr=[r for r in rows if r['mode']==mode]
    samples=[s for r in rr for s in r['gpu'] if s]
    markers=sorted(t for r in rr for t in r['marker_ms'])
    counters={}
    for k in sorted({k for s in samples for k in s}):
        values=[s[k] for s in samples if k in s]
        counters[k]=round((median if k.endswith('MiB') else mean)(values),4)
    return dict(samples=len(samples),counters=counters,events=len(markers),
                marker_ms=[median(markers),markers[int((len(markers)-1)*.95)]] if markers else None)

if __name__=='__main__':
    live=load('ui-full','solo rune gpui gpui solo rune rune gpui solo gpui rune rune gpui'.split())
    write_timings(live)
    diag=load('ui-gpu','rune gpui gpui rune'.split())
    diag+=load('ui-control',['solo','solo'])
    summary={m:aggregate(live,m) for m in ('solo','gpui','rune')}
    for m in ('solo','gpui','rune'):
        summary[m]['diagnostics']=diagnostics(diag,m)
    (dest/'summary.json').write_text(json.dumps(summary,indent=2))
    print(json.dumps(summary,indent=2))

