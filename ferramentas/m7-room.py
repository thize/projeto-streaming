"""Closed-room integration test with independent temporary certificates and synthetic video."""
import json,os,re,subprocess as sp,tempfile,time,threading,queue,psutil
from pathlib import Path
os.chdir(Path(__file__).resolve().parents[1])
exe=Path(os.getenv("M7_DIR","target/debug"))/"stream.exe"
jobs=[]
def start(*args):
    p=sp.Popen([exe,*args],env=env,stdin=sp.PIPE,stdout=sp.PIPE,stderr=sp.PIPE,text=True,encoding='utf8',errors='replace')
    p.lines=queue.Queue()
    def read():
        for s in p.stdout:p.lines.put(s.strip())
        p.lines.put(None)
    threading.Thread(target=read,daemon=True).start()
    jobs.append(p)
    return p
def line(p):
    msg=p.lines.get(timeout=8)
    if msg is None:
        print(p.stderr.read()[-900:])
        raise RuntimeError("unexpected termination")
    return msg
def send(p,text):
    p.stdin.write(text+'\n');p.stdin.flush()
def expect(msg):
    reply=line(host)
    if reply!=msg:raise AssertionError((msg,reply))
    print(msg,flush=True)
with tempfile.TemporaryDirectory(dir='target') as home:
    env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
    env.update(LOCALAPPDATA=str(Path(home).resolve()),STREAM_SECONDS='9')
    try:
        agent=start('agent','127.0.0.1:0')
        names=['alpha','beta','viewer','gamma']
        for name in names:
            send(agent,'pair '+name+(' view' if name=='viewer' else ' play'))
            ticket=line(agent)
            assert ticket.startswith('pairing ')
            child=start('pair-import',name)
            send(child,ticket.split()[1])
            assert child.wait(5)==0
        host=start('room','demo','127.0.0.1:0',*names)
        addresses={}
        for name in names:
            addresses[name]=re.fullmatch('slot '+name+r' (127\.0\.0\.1:\d+)',line(host))[1]
        def connect(name):
            p=start('paired-verify',addresses[name],name)
            expect('joined '+name)
            return p
        def grant(name):
            send(host,'grant '+name);expect('controller '+name)
        a=connect('alpha')
        expect('source-ready')
        grant('alpha')
        time.sleep(1.25)
        b=connect('beta')
        c=connect('viewer')
        send(host,'grant viewer');expect('denied')
        grant('beta')
        send(host,'revoke beta')
        expect('revoked beta')
        expect('observer-only')
        expect('left beta')
        assert b.wait(6)!=0
        grant('alpha')
        # Suspend only this script's own verification child while requesting a grant.
        delayed=connect('gamma')
        time.sleep(1.1)
        child=psutil.Process(delayed.pid)
        child.suspend()
        try:
            began=time.monotonic()
            send(host,'grant gamma')
            expect('controller alpha')
            restore_ms=round((time.monotonic()-began)*1000)
            assert 1450<=restore_ms<3000
        finally:
            child.resume()
        time.sleep(.3)
        send(host,'release');expect('observer-only')
        grant('alpha')
        assert host.wait(18)==0
        result=dict(failed_handoff_restored_ms=restore_ms,source_count=1,observer_denied=True,revoked=True,restored=True)
        for name,p in [('alpha',a),('viewer',c)]:
            assert p.wait(5)==0,p.stderr.read()[-600:]
            stats=json.loads(line(p))
            assert stats['delivered']>400 and stats['lost']==0
            log=p.stderr.read()
            assert ('controle_ativo=true' in log)==(name=='alpha')
            result[name]=stats
        print(result)
        Path('evidencias/m7/room.json').write_text(json.dumps(result,indent=2))
    finally:
        for p in reversed(jobs):
            if p.poll() is None:p.kill()
            p.wait()
