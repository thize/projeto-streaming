"""Counterbalanced NVENC test. Retain failed trials as data."""
from encoder import bench, root
import json
runs=[]
for i in range(4):
    for low in ([False,True] if i%2==0 else [True,False]):
        row=bench("h264_nvenc",60,1920,1080,True,low)
        row.update(pair=i+1,low_delay=low)
        runs.append(row)
        print(i+1,low,row["p50"],row["p99"],flush=True)
        (root/"runs"/"alternado.json").write_text(json.dumps(runs,indent=2))

