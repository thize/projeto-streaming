"""Exercise the production RAW1 parser without opening a playback window."""
import os,subprocess as sp,struct,json
from pathlib import Path
os.chdir(Path(__file__).resolve().parents[2])
exe='target/raw-extract/stream.exe'
env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
env['STREAM_RAW_INPUT']='1'
out={}
for name,data,expected in [
    ('empty',b'','RAW1 codec'),
    ('unknown',b'\x04','RAW1 codec'),
    ('short_header',b'\x01\x01','truncated RAW1'),
    ('empty_frame',b'\x01'+struct.pack('<I',0),'read packet'),
    ('oversized',b'\x01'+struct.pack('<I',8388609),'read packet'),
    ('short_body',b'\x01'+struct.pack('<I',120)+b'\x00\x00','truncated RAW1'),
]:
    c=sp.run([exe,'native-sink'],input=data,capture_output=True,env=env,timeout=8)
    log=c.stderr.decode(errors='replace')
    assert c.returncode!=0 and expected in log,(name,log)
    out[name]='rejected'
Path('evidencias/v3/packet-checks.json').write_text(json.dumps(out,indent=2))
print(out)

