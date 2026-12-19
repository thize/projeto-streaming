"""Compare capture workers locally. No stream, no saved video or audio."""
import ctypes as ct
from ctypes import wintypes as wt
import json,os,re,statistics as stats,subprocess as sp,time,tkinter as tk
from pathlib import Path
import psutil
os.chdir(Path(__file__).resolve().parents[2])
u=ct.windll.user32
u.SetProcessDpiAwarenessContext(ct.c_void_p(-4))
u.GetAncestor.restype=u.WindowFromPoint.restype=wt.HWND
app=tk.Tk()
app.overrideredirect(True)
app.geometry('1920x1080+0+0')
app.attributes('-topmost',True)
canvas=tk.Canvas(app,width=1920,height=1080,bg='#101d2e',highlightthickness=0)
canvas.pack()
for i,c in enumerate(['#fff','#ff0','#0ff','#0f0','#f0f','#f00','#00f']):
    canvas.create_rectangle(i*275,0,(i+1)*275,710,fill=c,outline='')
ball=canvas.create_oval(0,800,120,920,fill='white')
app.update()
hwnd=u.GetAncestor(wt.HWND(canvas.winfo_id()),2)
def verify():
    rect=wt.RECT()
    assert u.GetWindowRect(wt.HWND(hwnd),ct.byref(rect))
    assert (rect.left,rect.top,rect.right,rect.bottom)==(0,0,1920,1080)
    for x in (1,480,960,1440,1918):
        for y in (1,270,540,810,1078):
            window=u.WindowFromPoint(wt.POINT(x,y))
            if not window or u.GetAncestor(wt.HWND(window),2)!=hwnd: raise RuntimeError('ROI obstructed')

def run(method,index):
    verify()
    roi='output_idx=0:framerate=60:draw_mouse=0:video_size=1920x1080:offset_x=0:offset_y=0'
    spec=roi if method=='ddagrab' else f'hwnd={hwnd}:capture_cursor=0:max_framerate=60:width=-2:height=-2'
    log=Path(f'runs/roi-{index}.txt')
    with log.open('w') as err:
        worker=sp.Popen(['target/raw-extract/native/capture.exe',method,spec,'h264_nvenc','60','6000','7'],
                        stdout=sp.DEVNULL,stderr=err,env={**os.environ,'STREAM_TRACE':'1'})
        try:
            start=time.perf_counter()
            process=psutil.Process(worker.pid)
            initial=process.cpu_times()
            mem=[]
            next_check=0
            while worker.poll() is None:
                elapsed=time.perf_counter()-start
                if elapsed>15:raise TimeoutError('capture')
                x=int(elapsed*520)%1790
                canvas.coords(ball,x,800,x+120,920)
                app.update()
                verify()
                if elapsed>=next_check:
                    next_check=elapsed+.5
                    try:
                        cpu=process.cpu_times()
                        mem.append(process.memory_info().private/2**20)
                    except psutil.NoSuchProcess: pass
                time.sleep(.015)
            assert worker.returncode==0,log.read_text()[-250:]
        finally:
            if worker.poll() is None: worker.kill()
            worker.wait()
    frames=[(float(a),float(b)) for a,b in re.findall(r'CAP \d+ ([\d.]+) ([\d.]+)',log.read_text())][60:]
    encode=sorted((b-a)*1000 for a,b in frames)
    return dict(method=method,fps=(len(frames)-1)/(frames[-1][0]-frames[0][0]),private_MiB=stats.median(mem),
        encode50=stats.median(encode),encode95=encode[int(.95*(len(encode)-1))],
        cpu_s=cpu.user+cpu.system-initial.user-initial.system)
try:
    rows=[]
    for i,mode in enumerate(['gfxcapture','ddagrab','ddagrab','gfxcapture']):
        rows.append(run(mode,i))
        print(rows[-1],flush=True)
        Path('evidencias/v3/capture.json').write_text(json.dumps(rows,indent=2))
finally:
    app.destroy()

