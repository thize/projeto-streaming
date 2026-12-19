"""Verify the native Windows player independently from the capture chain."""
import ctypes as c, os, subprocess as sp, json, time, re
from ctypes import wintypes as w
from pathlib import Path
import psutil
os.chdir(Path(__file__).resolve().parents[1])
u=c.windll.user32
u.SetProcessDpiAwarenessContext(c.c_void_p(-4))
u.FindWindowExW.restype=u.WindowFromPoint.restype=w.HWND
u.GetDC.restype=w.HDC
out=Path('evidencias/video')/os.environ.get('VIDEO_SERIES','')
out.mkdir(parents=True,exist_ok=True)
fixture='target/bars.ts'
colors=['ffffff','ffff00','00ffff','00ff00','ff00ff','ff0000','0000ff','000000']
filters=','.join(f'drawbox=x={i*240}:w=240:h=900:color=0x{v}:t=fill' for i,v in enumerate(colors))
sp.run(['ffmpeg','-v','error','-y','-f','lavfi','-i','testsrc2=s=1920x1080:r=60,'+filters,
        '-frames:v','240','-c:v','libx264','-preset','ultrafast','-bf','0','-colorspace','smpte170m',
        '-color_range','tv','-f','mpegts',fixture],check=True)
data=Path(fixture).read_bytes()
packets=json.loads(sp.check_output(['ffprobe','-v','error','-show_packets','-show_entries','packet=pos','-of','json',fixture]))
pos=[int(x['pos']) for x in packets['packets']]+[len(data)]
pos[0]=0
assert len(pos)==241
def sample(pid):
    h=u.FindWindowExW(0,0,'StreamD3D11',None)
    owner=w.DWORD()
    u.GetWindowThreadProcessId(w.HWND(h),c.byref(owner))
    if not h or owner.value!=pid:return []
    u.SetWindowPos(w.HWND(h),w.HWND(-1),0,0,0,0,3)
    rgb=[]
    dc=u.GetDC(0)
    try:
        for i in range(8):
            pt=w.POINT(i*240+120,400)
            if not u.ClientToScreen(w.HWND(h),c.byref(pt)) or u.WindowFromPoint(pt)!=h:return []
            n=c.windll.gdi32.GetPixel(w.HDC(dc),pt.x,pt.y)
            if n==-1:return []
            rgb.append(bytes((n&255,n>>8&255,n>>16&255)).hex())
        return rgb
    finally:u.ReleaseDC(0,w.HDC(dc))
rows=[]
for delay,vsync,wait in [(0,0,1),(0,0,1),(40,0,1),(0,1,1),(0,0,0)]:
    env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
    env.update(STREAM_DELAY_MS=str(delay),STREAM_VSYNC=str(vsync),STREAM_DXGI_WAIT=str(wait))
    p=sp.Popen([Path(os.getenv('M1_DIR','target/async-extract'))/'stream.exe','native-sink'],stdin=sp.PIPE,stderr=sp.PIPE,env=env)
    start=time.perf_counter()
    checks=[]
    try:
        for i in range(240):
            p.stdin.write(data[pos[i]:pos[i+1]])
            p.stdin.flush()
            if not rows and i in (90,120,150,180,210):
                assert not psutil.Process(p.pid).children()
                if not delay and not vsync and wait:
                    rgb=sample(p.pid)
                    if rgb:checks.append(rgb)
            time.sleep(max(0,start+(i+1)/60-time.perf_counter()))
        p.stdin.close()
        assert p.wait(6)==0
    finally:
        if p.poll() is None:p.kill()
    log=p.stderr.read().decode(errors='replace')
    assert 'surface=d3d11va texture=103 video=1920x1080 client=1920x1080 flip=discard queue=1' in log
    decoded,shown,dropped=map(int,re.search(r'decoded=(\d+) presented=(\d+) superseded=(\d+)',log).groups())
    assert decoded==240==shown+dropped and shown>0
    if delay: assert dropped>100 and shown<110
    row=dict(delay=delay,vsync=vsync,wait=wait,decoded=decoded,presented=shown,drops=dropped,
             log=[x for x in log.splitlines() if x.startswith(('surface=','decoded=','startup_drops=','display='))])
    if not rows:
        assert len(checks)>=3,checks
        row.update(expected=colors,observed=checks)
        row['max_error']=max(abs(x-y) for rgb in checks[-3:] for a,b in zip(colors,rgb)
                             for x,y in zip(bytes.fromhex(a),bytes.fromhex(b)))
    rows.append(row)
    print(shown,dropped,row.get('max_error'),flush=True)
    (out/'acceptance.json').write_text(json.dumps(rows,indent=2))
assert rows[0]['max_error']<=8,rows[0]['observed']



