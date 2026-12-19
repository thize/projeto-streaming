"""Dois processos independentes. Captura apenas a cena sintética."""
import json, os, subprocess, time, hashlib, sys, re
from pathlib import Path
import psutil
root=Path(__file__).resolve().parents[1]
exe=root/'target'/os.getenv('PROFILE','release')/'stream.exe'
seconds=int(sys.argv[1]) if len(sys.argv)>1 else 1800
reliable=os.getenv('TEST_RELIABLE','1')
out=root/'runs'/f'v2-{reliable}-{seconds}'
out.mkdir(parents=True,exist_ok=True)
env={k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
env.update(STREAM_SECONDS=str(seconds),STREAM_RELIABLE=reliable,STREAM_FEC='1',STREAM_ENCODER='h264_nvenc',STREAM_HW='1')
jobs=[]
def start(args):
    proc=subprocess.Popen([str(exe),*args],env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,
        stderr=open(out/(args[0]+'.log'),'w'),text=True)
    jobs.append(proc)
    return proc
try:
    h=start(['host','demo','127.0.0.1:0'])
    addr=re.match(r'Host (127\.0\.0\.1:\d+) ',h.stdout.readline())[1]
    c=start(['verify',addr])
    c.stdin.write(h.stdout.readline())
    c.stdin.close()
    begin=time.monotonic()
    with open(out/'memory.csv','w') as f:
        print('seconds,processes,rss_bytes,cpu_seconds',file=f)
        while c.poll() is None:
            t=time.monotonic()-begin
            if t>seconds+30: raise TimeoutError()
            count=rss=0
            cpu=0.0
            for p in jobs:
                try:
                    parent=psutil.Process(p.pid)
                    for x in [parent]+parent.children(recursive=True):
                        rss+=x.memory_info().rss
                        a=x.cpu_times()
                        cpu+=a.user+a.system
                        count+=1
                except (psutil.Error,PermissionError): pass
            print(round(t,2),count,rss,round(cpu,3),sep=',',file=f,flush=True)
            time.sleep(1)
    result=dict(sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),seconds=seconds,
                host=h.wait(timeout=12),client=c.returncode,stats=json.loads(c.stdout.read() or '{}'))
    (out/'result.json').write_text(json.dumps(result,indent=2))
    print(result)
    assert result['host']==result['client']==result['stats']['lost']==0
finally:
    for p in jobs:
        if p.poll() is None:p.kill()
        p.wait()


