"""Encode-only matrix. Never mark a display or HDR path as passed from encoder throughput."""
from encoder import bench,root
import json,sys,subprocess
out=root/'evidencias/m4'
out.mkdir(exist_ok=True,parents=True)
rows=[]
for width,height in [(1920,1080),(3840,2160)]:
    for fps in [60,120,144]:
        for name in ['h264_nvenc','hevc_nvenc','av1_nvenc']:
            row=dict(encoder=name,width=width,height=height,fps=fps,physical_display_test=False,hdr_test=False,vrr_test=False)
            try:
                result=bench(name,fps,width,height,'--refresh' in sys.argv,True)
                for k in ('accepted','p50','p95','p99','checksum'):row[k]=result[k]
            except (subprocess.SubprocessError,ValueError,AssertionError,OSError,RuntimeError) as e:
                row.update(accepted=False,error=type(e).__name__)
            rows.append(row)
            (out/'matrix.json').write_text(json.dumps(rows,indent=2))
            print(name,width,fps,row['accepted'],flush=True)
