"""Summarize short exploratory trials, separate from matched runs."""
import json,statistics as stats
from pathlib import Path
root=Path(__file__).resolve().parents[2]
dest=root/'evidencias/v3'
dest.mkdir(parents=True,exist_ok=True)
records=[]
for path in sorted((root/'runs').glob('v3-*/*/result.json'))+[root/'runs/p0-dgram+push+pes/0-gpui/result.json']:
    r=json.loads(path.read_text())
    markers=r['marker_ms']
    record={k:r[k] for k in ('variant','seconds','mode','stats','shown','steady','startup','fps','marker_ms')}
    record['marker50']=stats.median(markers) if len(markers)>=9 else None
    records.append(record)
    print(record['mode'],record['variant'],record['marker50'],record['startup'],record['steady'],record['stats']['lost'])
(dest/'exploratory.json').write_text(json.dumps(records,indent=2))

