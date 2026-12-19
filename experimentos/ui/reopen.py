"""Local synthetic GPUI lifecycle check. Messages target our own windows only."""
from live import os,sp,Path,window,wt,u,time,re,json,psutil
base=Path(os.getenv('REOPEN_DIR','target/async-extract'))
output=Path(os.getenv('REOPEN_EVIDENCE','evidencias/async'))
env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
env.update(STREAM_NATIVE='1',STREAM_RELIABLE='1',STREAM_SECONDS='12',STREAM_LISTEN=os.environ.get('CHECK_OUTPUT','0'))
jobs=[]
def start(name,*args):
    p=sp.Popen([base/(name+'.exe'),*args],stdin=sp.PIPE,stdout=sp.PIPE,stderr=sp.PIPE,env=env)
    jobs.append(p)
    return p

def launch():
    p=start('launcher',ip)
    h=wt.HWND(window(p))
    time.sleep(1.2)
    return p,h

def close(p,h):
    assert u.PostMessageW(h,0x10,0,0)
    assert p.wait(5)==0

try:
    host=start('stream','host','demo','127.0.0.1:0')
    ip=re.match(rb'Host (127\.0\.0\.1:\d+) ',host.stdout.readline())[1].decode()
    first,h=launch()
    first.stdin.write(host.stdout.readline())
    first.stdin.flush()
    scale=u.GetDpiForWindow(h)/96
    point=(round(135*scale)<<16)+round(150*scale)
    for msg,key,param in ([(0x100,13,0x1c0001),(0x101,13,0xc01c0001)] if os.getenv('REOPEN_KEY') else [(0x200,0,point),(0x201,1,point),(0x202,0,point)]):
        assert u.PostMessageW(h,msg,key,param)
        time.sleep(.1)
    children=[]
    for _ in range(150):
        children=psutil.Process(first.pid).children()
        if children:break
        time.sleep(.02)
    if children:
        time.sleep(1)
        print('player running',children[0].is_running(),flush=True)
        children=psutil.Process(first.pid).children()
    if not children:
        close(first,h)
        raise RuntimeError(first.stderr.read()[-1024:].decode(errors='replace'))
    player=next(p for p in children if p.name()=='stream.exe')
    close(first,h)
    second,h=launch()
    assert player.is_running()
    close(second,h)
    assert b'active_sessions=1' in second.stderr.read()
    assert host.wait(20)==0
    player.wait(8)
    stats=json.loads(first.stdout.read())
    assert stats['delivered']>0 and not stats['lost']
    third,h=launch()
    close(third,h)
    assert b'active_sessions=0' in third.stderr.read()
    result=dict(listen=env['STREAM_LISTEN'],reopened_active=1,after_exit=0,stats=stats)
    (output/('reopen-audio.json' if env['STREAM_LISTEN']=='1' else 'reopen.json')).write_text(json.dumps(result,indent=2))
    print(result)
finally:
    for p in jobs:
        if p.poll() is None:p.kill()


