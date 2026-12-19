"""Only the test process's own window is shared. No screen or mic input."""
import os, time, subprocess, ctypes, tkinter as tk, json, re, threading
from pathlib import Path
root=Path(__file__).resolve().parents[1]
candidate=os.getenv('CHECK_RAU1')=='1'
raw=os.getenv('CHECK_RAW1')=='1'
out=root/'runs'/('window-raw1' if raw else 'window-rau1' if candidate else 'window')
out.mkdir(exist_ok=True)
app=tk.Tk()
app.title('Stream / WGC validation')
app.resizable(False,False)
canvas=tk.Canvas(app,width=960,height=540,bg='#13192b',highlightthickness=0)
canvas.pack()
for i,c in enumerate(['#eee','#dd2','#0dd','#0d0','#d0d','#d00','#00d']):
    canvas.create_rectangle(i*136,0,(i+1)*136,340,fill=c)
cursor=canvas.create_oval(0,400,45,445,fill='#ffffff')
app.update()
win=ctypes.windll.user32.GetAncestor(canvas.winfo_id(),2)
pid=ctypes.c_uint32()
ctypes.windll.user32.GetWindowThreadProcessId(win,ctypes.byref(pid))
assert win and pid.value==os.getpid()
env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
env.update(STREAM_HWND=str(win),STREAM_LIMIT='5',STREAM_RELIABLE='1',STREAM_ENCODER='h264_nvenc',STREAM_NATIVE='1')
exe=root/'target'/os.getenv('PROFILE','debug')/'stream.exe'
if candidate:
    env['STREAM_LOW_DELAY']='1'
    exe=root/'target'/'latency-extract'/'stream.exe'
if raw:
    env['STREAM_RAW']='1'
    exe=root/'target'/'raw-extract'/'stream.exe'
jobs=[]
def start(args):
    p=subprocess.Popen([exe,*args],text=True,env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=open(out/(args[0]+'.log'),'w'))
    jobs.append(p)
    return p
starttime=time.monotonic()
server=start(['host','window','127.0.0.1:0'])
ip=re.match(r'Host (127\.0\.0\.1:\d+) ',server.stdout.readline())[1]
c=start(['play',ip]);c.stdin.write(server.stdout.readline());c.stdin.close()
def tick():
    t=time.monotonic()-starttime
    x=int(t*250)%900
    canvas.coords(cursor,x,400,x+45,445)
    if c.poll() is not None or t>22:app.destroy()
    else:app.after(15,tick)
try:
    tick();app.mainloop()
    assert c.wait(timeout=3)==0 and server.wait(timeout=3)==0
    stats=json.loads(c.stdout.read())
    print(stats)
    assert stats['lost']==0 and stats['bytes']>0
    if candidate or raw:
        log=(out/'play.log').read_text(errors='replace')
        assert 'surface=d3d11va' in log and 'steady_drops=0' in log
        if raw:
            assert 'RAW1 h264_nvenc' in (out/'host.log').read_text(errors='replace')
        else:
            assert 'direct_ts=1' in log
    (out/'result.json').write_text(json.dumps(stats,indent=2))
finally:
    for p in jobs:
        if p.poll() is None:p.kill()
        p.wait()

