"""Revoke twice, verify the old credential cannot restart a session."""
import os,subprocess,re,sys,time,json
from pathlib import Path
root=Path(__file__).resolve().parents[1]
exe=root/'target'/os.getenv('PROFILE','distribution')/('stream.exe' if os.name=='nt' else 'stream')
env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
env.update(STREAM_SECONDS='18',STREAM_RELIABLE='1')
procs=[]
def start(args):
    p=subprocess.Popen([exe,*args],env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True)
    procs.append(p)
    return p
def send(p,value):
    p.stdin.write(value+'\n');p.stdin.flush()
def share():
    send(agent,'share demo')
    addr=re.match(r'Host (127\.0\.0\.1:\d+) ',agent.stdout.readline())[1]
    return addr,agent.stdout.readline().strip()
def verify(addr,key):
    p=start(['verify',addr])
    send(p,key)
    return p
try:
    agent=start(['agent','127.0.0.1:0'])
    address,secret=share()
    client=verify(address,secret)
    time.sleep(2)
    assert client.poll() is None
    send(agent,"revoke")
    assert agent.stdout.readline().strip()=='revoked'
    assert client.wait(timeout=10)!=0
    send(agent,'revoke')
    assert agent.stdout.readline().strip()=='revoked'
    address,next_key=share()
    assert secret!=next_key
    stale=verify(address,secret)
    assert stale.wait(timeout=10)!=0
    send(agent,'quit')
    assert agent.wait(timeout=10)==0
    print('OK active revocation, repeat, renewal, rejected replay, shutdown')
finally:
    for p in procs:
        if p.poll() is None:p.kill()
        p.wait()

