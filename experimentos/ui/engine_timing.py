"""Infer stage times by matching ordered, lossless units after warm-up."""
import json,re,csv
from pathlib import Path
from statistics import median
root=Path(__file__).resolve().parents[2]
rows=[]
for trial in sorted((root/'runs/engine-ready/marker').glob('*-raw+sdk+ready')):
    r=json.loads((trial/'result.json').read_text())
    s=(trial/'scene.txt').read_text()
    video=(trial/'play.txt').read_text()
    count=int(re.search(r'engine_frames=(\d+)',(trial/'host.txt').read_text())[1])
    frames=[(float(t),float(d)) for t,d in re.findall(r'FRAME ([0-9.]+) ([0-9.]+)',s) if float(d)>.01]
    shown={int(i):float(t) for i,t in re.findall(r'AB (\d+) [\d.]+ ([\d.]+)',video)}
    assert len(frames) in (count,count+1) and not r['steady'] and len(shown)+r['startup']==count
    for t0,render,total in zip(r['marker_start'],map(float,re.findall(r'RENDER ([0-9.]+)',s)),r['marker_ms']):
        i=next(i for i,(t,d) in enumerate(frames[:count]) if t>=render)
        t,d=frames[i]
        assert 0<=t-render<.01
        present=shown[i+1-r['startup']]
        parts=[(t-t0)*1000,d,(present-t)*1000-d,total-(present-t0)*1000]
        rows.append([trial.name,i+1,*[round(v,4) for v in parts],total])
dest=root/'evidencias/engine-ready'
dest.mkdir(exist_ok=True)
with (dest/'timing.csv').open('w',newline='') as f:
    writer=csv.writer(f)
    writer.writerow(['session','frame','command_to_submit','submit_and_pipe','rest_to_present','after_present','total_ms'])
    writer.writerows(rows)
print(len(rows),[round(median(col),3) for col in list(zip(*rows))[2:]])

