"""Evaluate host bandwidth using QUIC UDP TX totals and IPv4 overhead."""
import json,os,re,subprocess as sp,time
from pathlib import Path
base={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
out=[]
for transport in ['reliable','rtp']:
    env=base.copy()
    env.update(STREAM_SECONDS='5',STREAM_MAX_KBPS='4500',STREAM_KBPS='6000',
               STREAM_RELIABLE=str(int(transport=='reliable')),STREAM_RTP='1',STREAM_FEC='1')
    start=time.monotonic()
    run=sp.run([Path('target')/os.getenv('PROFILE','distribution')/('stream.exe' if os.name=='nt' else 'stream'),'check'],env=env,capture_output=True,timeout=35)
    print(run.stderr.decode(errors='replace')[-310:])
    run.check_returncode()
    rate=int(re.search(rb'wire_kbps=(\d+)',run.stderr)[1])
    stats=json.loads(run.stdout)
    elapsed=round(time.monotonic()-start,3)
    out.append(dict(seconds=elapsed,transport=transport,kbps=rate,budget=4500,stats=stats))
    assert 0<rate<=4500 and stats['lost']==0
(Path(os.getenv('REPORT_DIR','evidencias/desktop'))/'wire.json').write_text(json.dumps(out,indent=2))
