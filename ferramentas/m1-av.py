"""Flash on our own window vs predicted presentation of decoded Opus in WASAPI."""
import ctypes as c, os, subprocess as sp, json, time, re, struct, threading, queue, math, statistics
from ctypes import wintypes as w
from pathlib import Path
os.chdir(Path(__file__).resolve().parents[1])
u=c.windll.user32
u.SetProcessDpiAwarenessContext(c.c_void_p(-4))
u.FindWindowExW.restype=u.WindowFromPoint.restype=w.HWND
u.GetDC.restype=w.HDC
root=Path(os.getenv('M1_DIR','target/m1-av'))
out=Path('evidencias/m1/av')
out.mkdir(exist_ok=True,parents=True)
exe=root/'stream.exe'
env={k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
pattern=Path('target/m1-flash.h264')
sp.run(['ffmpeg','-v','error','-y','-f','lavfi','-i',
        'color=black:size=1920x1080:rate=60,drawbox=x=840:y=420:w=240:h=240:color=white:t=fill:enable=between(n\\,15\\,20)',
        '-frames:v','60','-c:v','libx264','-preset','ultrafast','-threads','4','-g','60','-bf','0','-f','h264',pattern],check=True)
sizes=json.loads(sp.check_output(['ffprobe','-v','error','-show_packets','-show_entries','packet=pos,size','-of','json',pattern]))['packets']
data=pattern.read_bytes()
frames=[struct.pack('<I',int(p['size']))+data[int(p['pos']):int(p['pos'])+int(p['size'])] for p in sizes]
assert len(frames)==60
def find_window(pid):
    h=None
    while True:
        h=u.FindWindowExW(0,w.HWND(h),'StreamD3D11',None)
        if not h:return None
        owner=w.DWORD()
        u.GetWindowThreadProcessId(w.HWND(h),c.byref(owner))
        if owner.value==pid:return h

def sample(h):
    pt=w.POINT(960,540)
    if not u.ClientToScreen(w.HWND(h),c.byref(pt)) or u.WindowFromPoint(pt)!=h:return None
    dc=u.GetDC(0)
    try:
        n=c.windll.gdi32.GetPixel(w.HDC(dc),pt.x,pt.y)
        return None if n==-1 else (n&255)>210
    finally:u.ReleaseDC(0,w.HDC(dc))

def command(s):
    a.stdin.write((s+'\n').encode())
    a.stdin.flush()
def reader():
    for line in a.stdout:q.put(line.decode().strip())
def stamp():
    n=c.c_longlong()
    c.windll.kernel32.QueryPerformanceCounter(c.byref(n))
    return n.value/freq.value
freq=c.c_longlong()
c.windll.kernel32.QueryPerformanceFrequency(c.byref(freq))
q=queue.Queue()
rows=[]
a=sp.Popen([exe,'audio-test'],env=env,stdin=sp.PIPE,stdout=sp.PIPE,stderr=sp.PIPE)
v=None
try:
    threading.Thread(target=reader,daemon=True).start()
    names=json.loads(q.get(timeout=8))
    print('compatible',len(names),flush=True)
    targets=[int(v) for v in os.environ.get('M1_OUTPUTS','0,1').split(',')]
    assert len(targets)==2 and len(set(targets))==2 and all(0<=t<len(names) for t in targets)
    command(str(targets[0]))
    assert q.get(timeout=6)=='ready'
    v=sp.Popen([exe,'native-sink'],env=dict(env,STREAM_RAW_INPUT='1',STREAM_READY_PIPE='1'),stdin=sp.PIPE,stdout=sp.PIPE,stderr=sp.PIPE)
    assert v.stdout.read(1)==b'R'
    v.stdin.write(b'\x01')
    h=None
    for phase,target in enumerate([targets[0],targets[1],targets[0]]):
        if phase:
            command(str(target))
            assert q.get(timeout=6)=='ready'
        for rep in range(5):
            start=time.perf_counter()
            flash=None
            dark=False
            for i,frame in enumerate(frames):
                if i==15:
                    trigger=stamp()
                    command('pulse')
                v.stdin.write(frame)
                v.stdin.flush()
                if not h and i>=3:
                    h=find_window(v.pid)
                    if h:u.SetWindowPos(w.HWND(h),w.HWND(-1),40,100,0,0,0x11)
                deadline=start+(i+1)/60
                if i==12 and h:dark=sample(h) is False
                while h and 15<=i<=23 and not flash and time.perf_counter()<deadline:
                    if sample(h):
                        flash=stamp()
                        break
                    time.sleep(.002)
                time.sleep(max(0,deadline-time.perf_counter()))
            hit,us,frames_out,switches=q.get(timeout=2).split()
            assert hit=='hit' and int(switches)==phase and dark and flash,(phase,rep,hit,switches,dark,flash)
            sound=int(us)/1e6
            assert trigger<=sound<=trigger+.3
            row=dict(output=target,switches=phase,clock_frames=int(frames_out),visual_ms=round(1000*(flash-trigger),3),
                     audio_ms=round(1000*(sound-trigger),3),signed_delta_ms=round(1000*(sound-flash),3))
            rows.append(row)
            print(row,flush=True)
    command('quit')
    v.stdin.close()
    assert a.wait(5)==v.wait(5)==0
    log=a.stderr.read().decode(errors='replace')
    (out/"audio.log").write_text(log)
    delta=sorted(abs(r['signed_delta_ms']) for r in rows)
    report=dict(backend='WASAPI',timing='QPC, GetPixel and estimated CPAL playback',rate=48000,
                median_abs_ms=statistics.median(delta),p95_abs_ms=delta[math.ceil(len(delta)*.95)-1],
                counters=dict(re.findall(r'(\w+)=(\d+)',log)),samples=rows)
    (out/'report.json').write_text(json.dumps(report,indent=2))
    assert all(a['clock_frames']<b['clock_frames'] for a,b in zip(rows,rows[1:]))
    assert report['p95_abs_ms']<=40 and int(report['counters']['output_changes'])==2
    assert int(report['counters']['overflow_blocks'])==0
finally:
    for p in (v,a):
        if p and p.poll() is None:p.kill();p.wait()



