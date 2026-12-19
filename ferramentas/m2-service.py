"""Exercise protected pairing and cancellation with no external devices or real games."""
import json,os,re,subprocess as sp,tempfile,time,threading,queue
from pathlib import Path
os.chdir(Path(__file__).resolve().parents[1])
exe=Path(os.getenv('M2_DIR','target/debug'))/'stream.exe'
out=Path('evidencias/m2')
out.mkdir(parents=True,exist_ok=True)
jobs=[]
def start(*args):
    p=sp.Popen([exe,*args],env=env,stdin=sp.PIPE,stdout=sp.PIPE,stderr=sp.DEVNULL,text=True,encoding='utf8')
    p.lines=queue.Queue()
    def reader():
        for s in p.stdout:p.lines.put(s.strip())
        p.lines.put(None)
    threading.Thread(target=reader,daemon=True).start()
    jobs.append(p)
    return p
def line(p):
    s=p.lines.get(timeout=8)
    assert s is not None,'unexpected termination'
    return s
def send(p,text):
    p.stdin.write(text+'\n')
    p.stdin.flush()
def serve():
    s=start('service','127.0.0.1:0')
    assert line(s)=='service ready'
    return s,start('operator')
def connect():
    send(op,'serve peer demo')
    addr=re.fullmatch(r'Paired (127\.0\.0\.1:\d+) / demo',line(op))[1]
    return start('paired-verify',addr,'pc')
def stop():
    send(op,'quit')
    assert op.wait(6)==0
    service.terminate()
    service.wait(6)
with tempfile.TemporaryDirectory(dir='target') as home:
    env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
    env.update(LOCALAPPDATA=str(Path(home).resolve()),STREAM_SECONDS='4',STREAM_RELIABLE='1')
    try:
        service,op=serve()
        send(op,'pair peer view')
        invite=line(op)
        assert invite.startswith('pairing ')
        p=start('pair-import','pc')
        send(p,invite.split()[1])
        assert p.wait(5)==0
        c=connect()
        stats=json.loads(line(c))
        assert c.wait(8)==0 and stats['delivered']>0 and not stats['lost']
        assert line(op)=='idle'
        stop()
        service,op=serve()
        c=connect()
        time.sleep(1.5)
        assert c.poll() is None
        send(op,'forget peer')
        assert line(op)=='forgotten'
        assert c.wait(10)!=0
        send(op,'serve peer demo')
        assert line(op)=='idle'
        send(op,'pair peer view')
        assert invite!=line(op)
        stale=connect()
        assert stale.wait(10)!=0
        assert line(op)=='idle'
        stop()
        result=dict(restart=True,revoked=True,stale_refused=True,stats=stats)
        (out/'service.json').write_text(json.dumps(result,indent=2))
        print(result)
    finally:
        for p in reversed(jobs):
            if p.poll() is None:p.kill()
            p.wait()

