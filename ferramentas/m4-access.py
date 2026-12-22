"""Check only a test vault, with keystrokes addressed to this launcher's HWND."""
import sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'experimentos/ui'))
from live import os,sp,window,wt,u,time,json
import tempfile
base=Path(os.getenv('M4_DIR','target/distribution'))
exe=base/'stream.exe'
with tempfile.TemporaryDirectory(dir='target') as home:
    env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
    env.update(LOCALAPPDATA=str(Path(home).resolve()))
    def peers():
        return json.loads(sp.check_output([exe,'permissions'],env=env))
    agent=sp.Popen([exe,'agent','127.0.0.1:0'],env=env,stdin=sp.PIPE,stdout=sp.PIPE,stderr=sp.DEVNULL)
    app=None
    try:
        assert peers()==[]
        agent.stdin.write(b'pair test view\n');agent.stdin.flush()
        assert agent.stdout.readline().startswith(b'pairing ')
        saved=peers()
        assert len(saved)==1 and {'id','profile','revision','perms'} <= set(saved[0]) <= {'id','profile','revision','perms','name'} and saved[0]['profile']=='View'
        app=sp.Popen([base/'launcher.exe'],env=env)
        hwnd=wt.HWND(window(app))
        def key(k):
            scan=u.MapVirtualKeyW(k,0)<<16
            assert u.PostMessageW(hwnd,0x100,k,scan|1)
            time.sleep(.07)
            assert u.PostMessageW(hwnd,0x101,k,scan|0xc0000001)
            time.sleep(.2)
        time.sleep(1)
        key(80)
        time.sleep(1)
        key(88);key(88)
        assert peers()==saved
        key(88);key(13)
        for _ in range(20):
            if peers()==[]:break
            time.sleep(.15)
        assert peers()==[]
        assert u.PostMessageW(hwnd,0x10,0,0)
        assert app.wait(6)==0
        result=dict(launcher=True,metadata_only=True,cancelled=True,revoked=True)
        Path('evidencias/m4/access.json').write_text(json.dumps(result,indent=2))
        print(result)
    finally:
        for p in [app,agent]:
            if p and p.poll() is None:p.kill();p.wait()
