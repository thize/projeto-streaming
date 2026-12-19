"""Acceptance for B06. Use the full run, including startup. No percentiles inferred from bins."""
import csv,json
from pathlib import Path
root=Path(__file__).resolve().parents[1]
p=root/'evidencias/m1/video-1801'
r=json.loads((p/'report.json').read_text())
samples=list(csv.DictReader((p/'memory.csv').open()))
assert len(samples)>1700 and r['duration_s']>=1800 and r['exit']==0
assert r['decoded']==r['sent']==r['presented']+r['steady_drops']+r['startup_drops']
assert r['dwm_hz']>1 and r['adapter'] and '1920x1080' in r['surface']
assert r['overlay']==1 and len(r['histograms'])==6
assert sum(r['histograms']['decode'])==r['decoded']
assert all(sum(r['histograms'][n])==r['presented'] for n in ['queue','video_processor','present','ready_to_present'])
assert all(t['status']=='failed' for t in json.loads((root/'evidencias/m1/failures.json').read_text()))
epoch=[next(s for s in samples if float(s['elapsed'])>=t) for t in range(60,1800,300)]
result={'duration_s':round(r['duration_s'],2),'fps':round(r['presented']/r['duration_s'],4),
        'drops_pct':round(100*r['superseded']/r['sent'],4),'minutes':epoch,
        'histogram_counts':{k:sum(v) for k,v in r['histograms'].items()}}
(p/'summary.json').write_text(json.dumps(result,indent=2))
print(result['duration_s'],result['fps'],result['drops_pct'],r['presented'],r['startup_drops'],r['steady_drops'],r['dwm_hz'],r['rss_bytes'],r['private_bytes'],r['occluded'],r['dxgi_timeouts'])
