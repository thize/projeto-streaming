"""Validate campo.ps1 host and client with a private synthetic window on loopback."""
from pathlib import Path
import json,os,socket,subprocess as sp,sys
root=Path(__file__).resolve().parents[1]
os.chdir(sys.argv[1])
env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as sock:
    sock.bind(('127.0.0.1',0))
    addr='127.0.0.1:'+str(sock.getsockname()[1])
jobs=[]
def start(args):
    p=sp.Popen(args,env=env,stdout=sp.PIPE,stderr=sp.DEVNULL,stdin=sp.PIPE)
    jobs.append(p)
    return p
try:
    scene=start(['native/scene.exe'])
    hwnd=int(scene.stdout.readline())
    args=['pwsh','-NoProfile','-File','campo.ps1','-Endpoint',addr,'-Source','window','-Transport','raw','-Seconds','6']
    host=start(args+['-Side','host','-WindowId',str(hwnd)])
    assert host.stdout.readline().startswith(b'Host '+addr.encode())
    token=host.stdout.readline()
    assert token.strip()
    client=start(args+['-Side','client'])
    client.communicate(token,timeout=30)
    assert client.returncode==0 and host.wait(10)==0
    def load(side,item):
        f=max(Path('.').glob('field-'+side+'-*/'+item+'.json'),key=lambda x:x.stat().st_mtime_ns)
        return json.loads(f.read_text(encoding='utf-8-sig'))
    events=load('host','capture')
    stats=load('client','stats')
    assert events[0]['frame']==1 and events[0]['output']=='1920x1080'
    assert stats['delivered']>0 and stats['lost']==0
    for side in ('host','client'):
        assert load(side,'run')['exit']==0
    report=json.dumps(dict(events=events,stats=stats),indent=2)
    (root/'evidencias/m2/field.json').write_text(report)
    print(report)
finally:
    for job in jobs[::-1]:
        if job.poll() is None:job.kill()
        job.wait()
