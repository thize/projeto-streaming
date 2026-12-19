"""Verify the two real error paths and local export without retaining user data."""
import json,os,subprocess as sp,tempfile
from pathlib import Path
os.chdir(Path(__file__).resolve().parents[1])
exe=Path(os.getenv('M1_DIR','target/m1-av'))/'stream.exe'
out=Path('evidencias/m1/failures.json')
reports=[]
with tempfile.TemporaryDirectory(dir='target') as folder:
    env={k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
    env.update(STREAM_REPORT_DIR=folder,STREAM_RAW_INPUT='1')
    for args,payload,stage in [(['native-sink'],b'\xff','decode'),
                               (['play','127.0.0.1:1'],b'test-private-placeholder\n','authenticate')]:
        p=sp.run([exe,*args],input=payload,env=env,capture_output=True,timeout=12)
        assert p.returncode!=0
        files=list(Path(folder).glob('*.json'))
        assert len(files)==1
        body=files[0].read_bytes()
        assert b'127.0.0.1' not in body and b'private-placeholder' not in body
        report=json.loads(body)
        assert report['stage']==stage and report['status']=='failed'
        reports.append(report)
        files[0].unlink()
out.write_text(json.dumps(reports,indent=2))
print('failure exports OK')
