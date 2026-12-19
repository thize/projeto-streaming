"""Windows WGC test. Captures only a generated window owned by this process."""
import ctypes as ct
from ctypes import wintypes as wt
import json, os, re, statistics, subprocess as sp, sys, time, tkinter as tk
from pathlib import Path
import psutil

os.chdir(Path(__file__).resolve().parents[2])
u=ct.windll.user32
u.SetProcessDpiAwarenessContext(ct.c_void_p(-4))
u.GetAncestor.restype=wt.HWND
u.FindWindowExW.restype=wt.HWND
u.GetDC.restype=wt.HDC
callback=ct.WINFUNCTYPE(wt.BOOL,wt.HWND,wt.LPARAM)
def owner(h):
    pid=wt.DWORD()
    u.GetWindowThreadProcessId(wt.HWND(h),ct.byref(pid))
    return pid.value
def rect(h,client=True):
    r=wt.RECT()
    assert (u.GetClientRect if client else u.GetWindowRect)(wt.HWND(h),ct.byref(r))
    return r.right-r.left,r.bottom-r.top
def window(proc):
    found=[]
    @callback
    def check(h,_):
        if owner(h)==proc.pid and u.IsWindowVisible(wt.HWND(h)) and rect(h)[0]>300:
            found.append(h)
        return True
    for _ in range(160):
        u.EnumWindows(check,0)
        if found:
            h=found[0]
            w,l=rect(h)
            x,y=rect(h,False)
            order=-1 if os.getenv('UI_PIN')=='1' else 0
            assert u.SetWindowPos(wt.HWND(h),wt.HWND(order),30,40,1920+x-w,1080+round(48*u.GetDpiForWindow(wt.HWND(h))/96)+y-l,0x40)
            return h
        assert proc.poll() is None,'UI terminated'
        time.sleep(.05)
    raise RuntimeError('no UI window')
def quant(v,q):
    return round(sorted(v)[int((len(v)-1)*q)],4)
def probe_pixel(child):
    pt=wt.POINT(300,400)
    if not u.ClientToScreen(wt.HWND(child),ct.byref(pt)): return None
    u.WindowFromPoint.restype=wt.HWND
    if u.WindowFromPoint(pt)!=child: return None
    dc=u.GetDC(0)
    try:
        value=ct.windll.gdi32.GetPixel(wt.HDC(dc),pt.x,pt.y)
        if value==-1: return None
        r,g,b=value&255,(value>>8)&255,(value>>16)&255
        if r>180 and b<70 and g<70: return 'red'
        if b>180 and r<70 and g<70: return 'blue'
    finally:
        u.ReleaseDC(0,wt.HDC(dc))
    return None

def trial(mode,sec,out):
    out.mkdir(parents=True,exist_ok=True)
    env={k:v for k,v in os.environ.items() if not k.startswith(('STREAM_','AB_'))}
    app=tk.Tk()
    app.title('Local WGC test')
    app.resizable(False,False)
    app.geometry('+80+120')
    canvas=tk.Canvas(app,width=1920,height=1080,highlightthickness=0,bg='#161a30')
    canvas.pack()
    for i,color in enumerate(['#ffffff','#ffff00','#00ffff','#00ff00','#ff00ff','#ff0000','#0000ff']):
        canvas.create_rectangle(i*275,0,(i+1)*275,710,fill=color,outline='')
    ball=canvas.create_oval(0,800,120,920,fill='white')
    diag=os.getenv('UI_DIAG')=='1'
    if diag:
        from gpu import Engines
        counters=Engines()
        marker=canvas.create_rectangle(180,240,440,510,fill='red',outline='')
        readings=[]
        observed=[]
        marker_start=[]
        next_change=3
        color='red'
        pending=None
        next_sample=2
        initial=False
    app.update()
    source=u.GetAncestor(wt.HWND(canvas.winfo_id()),2)
    assert source and owner(source)==os.getpid()
    env.update(STREAM_HWND=str(source),STREAM_LIMIT=str(sec),STREAM_RELIABLE='1',
               STREAM_ENCODER='h264_nvenc',STREAM_NATIVE='1',STREAM_FPS='60',STREAM_VSYNC='0')
    variant=os.environ.get('UI_VARIANT','original')
    options=set(variant.split('+'))
    assert options<=set('original base push pes fast direct nowait raw hevc av1 dgram trace tear sdk ready async'.split())
    if 'async' in options:env['STREAM_ASYNC_NVENC']='1'
    if 'ready' in options:env['STREAM_WAIT_VIDEO']='1'
    engine=os.getenv('TEST_ENGINE')=='1'
    if 'sdk' in options:
        assert engine and 'raw' in options
        import secrets
        env['STREAM_ENGINE_KEY']=secrets.token_hex(16)
    if 'tear' in options: env['STREAM_TEARING']='1'
    if 'raw' in options: env['STREAM_RAW']='1'
    if 'trace' in options: env['STREAM_TRACE']='1'
    if 'hevc' in options: env['STREAM_ENCODER']='hevc_nvenc'
    if 'av1' in options: env['STREAM_ENCODER']='av1_nvenc'
    if 'dgram' in options: env['STREAM_RELIABLE']='0'
    if 'nowait' in options: env['STREAM_DXGI_WAIT']='0'
    if 'fast' in options: env['STREAM_LOW_DELAY']='1'
    if 'push' in options: env['STREAM_PUSH']='1'
    if 'pes' in options: env['STREAM_PES']='1'
    if 'direct' in options: env['AB_NOPARSE']='1'
    jobs=[]
    def start(label,*args):
        with (out/(label+'.txt')).open('w') as log:
            p=sp.Popen(args,env=env,stdin=sp.PIPE,stdout=sp.PIPE,stderr=log,text=True)
        jobs.append(p)
        return p
    try:
        exe='target/ui-ab/target/stream.exe' if variant=='original' else 'target/ui-ab/target/fast.exe'
        if engine:
            app.withdraw()
            scene=start('scene','target/ui-ab/target/native/scene.exe')
            source=int(scene.stdout.readline())
            assert owner(source)==scene.pid
            env['STREAM_HWND']=str(source)
            time.sleep(.35)
        if os.getenv('UI_TIMELINE')=='1':
            assert diag and 'raw' in options and 'trace' in options and 'av1' not in options and 'hevc' not in options
            exe='target/timeline/target/fast.exe'
        ui=None
        if mode!='solo':
            ui=start('ui',{'rune':'target/rune-src/target/release/examples/stream_ab.exe',
                        'gpui':'target/distribution/examples/gpui_ab.exe'}[mode])
            parent=window(ui)
            env.update(AB_PARENT=str(parent),AB_PID=str(ui.pid))
            time.sleep(1.5)
            if engine and mode=="gpui":
                expected=(1920,1080+round(48*u.GetDpiForWindow(wt.HWND(parent))/96))
                if u.IsIconic(wt.HWND(parent)):
                    u.ShowWindow(wt.HWND(parent),9)
                    time.sleep(.25)
                if rect(parent)!=expected:
                    parent=window(ui)
                    env["AB_PARENT"]=str(parent)
                    time.sleep(.25)
                assert rect(parent)==expected,("invalid parent before session",rect(parent))
            print(mode,rect(parent),flush=True)
        host=start('host',exe,'host','window','127.0.0.1:0')
        ip=re.match(r'Host (127\.0\.0\.1:\d+) ',host.stdout.readline())[1]
        c=start('play',exe,'play',ip)
        c.stdin.write(host.stdout.readline())
        c.stdin.close()
        start_at=time.perf_counter()
        next_tick=0
        samples=[]
        system=[]
        next_cpu=1
        tracked={}
        last=0
        child=None
        process=psutil.Process(ui.pid) if ui else None
        if process: process.cpu_percent()
        while c.poll() is None:
            elapsed=time.perf_counter()-start_at
            if elapsed>sec+15: raise TimeoutError('play')
            x=int(elapsed*520)%1790
            canvas.coords(ball,x,800,x+120,920)
            app.update()
            if variant!='original' and elapsed>=next_cpu and elapsed<sec:
                next_cpu=elapsed+1
                cpu_total=private=0
                for root in jobs:
                    try:
                        proc=psutil.Process(root.pid)
                        for task in [proc]+proc.children(recursive=True):
                            proc2=tracked.setdefault(task.pid,task)
                            cpu_total+=proc2.cpu_percent()
                            private+=proc2.memory_info().private
                    except psutil.NoSuchProcess:
                        pass
                if elapsed>=2: system.append([round(cpu_total,3),round(private/2**20,3)])
            if diag and not ui and not child and elapsed>1:
                owned={p.pid for p in psutil.Process(c.pid).children()}
                candidate=u.FindWindowExW(0,0,'StreamD3D11',None)
                if candidate and owner(candidate) in owned:
                    child=candidate
                    if os.getenv('UI_PIN')=='1':
                        assert u.SetWindowPos(wt.HWND(child),wt.HWND(-1),0,0,0,0,3)
            if diag and child and 2<elapsed<sec and u.IsWindow(wt.HWND(child)):
                if elapsed>=next_sample:
                    pids={owner(child):'video'}
                    if engine:pids[scene.pid]='scene'
                    if ui: pids[ui.pid]='ui'
                    if variant!='original':
                        for task in psutil.Process(host.pid).children():
                            pids[task.pid]='encoder'
                    readings.append(counters.read(pids))
                    next_sample=elapsed+1
                if pending is not None or not initial:
                    if probe_pixel(child)==color:
                        initial=True
                        if pending is not None:
                            observed.append(round((time.perf_counter()-pending)*1000,2))
                            pending=None
                if initial and elapsed>=next_change and pending is None and elapsed<sec-.5:
                    color='blue' if color=='red' else 'red'
                    pending=time.perf_counter()
                    marker_start.append(pending)
                    if engine:
                        assert u.PostMessageW(wt.HWND(source),0x8007,int(color=='blue'),0)
                    else:
                        canvas.itemconfigure(marker,fill=color)
                        app.update()
                    next_change=elapsed+.53
            if elapsed>=next_tick:
                next_tick=elapsed+.25
                log=(out/'play.txt').read_text(errors='replace')
                numbers=re.findall(r'^AB (\d+) ',log,re.M)
                if numbers:
                    last=int(numbers[-1])
                if ui:
                    assert ui.poll() is None
                    ui.stdin.write(f'STREAM   /   LIVE      H.264     60 Hz      QUIC      {last:05} frames\n')
                    ui.stdin.flush()
                    if last>60 and not child:
                        child=u.FindWindowExW(wt.HWND(parent),0,'StreamD3D11',None)
                        if child:
                            assert u.IsWindowVisible(wt.HWND(child))
                    cpu=process.cpu_percent()
                    if elapsed>2:
                        samples.append([cpu,process.memory_info().private/2**20])
            time.sleep(.003 if diag and pending is not None else .015)
        assert c.returncode==0 and host.wait(6)==0
        stats=json.loads(c.stdout.read())
        assert stats['bytes']>0
        log=(out/'play.txt').read_text(errors='replace')
        frames=[(float(d),float(t)) for d,t in re.findall(r'^AB \d+ ([\d.]+) ([\d.]+)',log,re.M)]
        drops=re.search(r'startup_drops=(\d+) steady_drops=(\d+)',log)
        assert len(frames)>sec*30 and drops
        warm=[(d,t) for d,t in frames if t-frames[0][1]>=2]
        delays,times=zip(*warm)
        gaps=[1000*(b-a) for a,b in zip(times,times[1:])]
        row=dict(mode=mode,seconds=sec,stats=stats,shown=len(frames),startup=int(drops[1]),steady=int(drops[2]),
                 fps=round((len(times)-1)/(times[-1]-times[0]),2),gap99=quant(gaps,.99),
                 ready_ms=[quant(delays,q) for q in (.5,.95,.99)],surface=re.search(r'surface=.*',log)[0])
        if ui:
            ticks=re.findall(r'tick .*?(\d+) frames',(out/'ui.txt').read_text(errors='replace'))
            assert 'embedded=1920x1080 ' in log and child and len(set(ticks))>sec and int(ticks[-1])>60,(child,ticks[-4:])
            cpu,mem=zip(*samples)
            row.update(embed=re.search(r'embedded=.*',log)[0],updates=len(ticks),cpu=round(statistics.mean(cpu),2),
                       private=round(statistics.median(mem),2))
        row['startup_ms']=round(1000*(frames[0][1]-start_at),3)
        if variant!='original':
            row.update(variant=variant,resources=system)
        if diag:
            row.update(gpu=readings,marker_ms=observed,marker_start=marker_start)
        print(row,flush=True)
        (out/'result.json').write_text(json.dumps(row,indent=2))
    finally:
        if diag: counters.close()
        for p in reversed(jobs):
            if p.poll() is None: p.kill()
            p.wait()
        app.destroy()
if __name__=='__main__':
    for i,mode in enumerate(sys.argv[3:]):
        trial(mode,int(sys.argv[2]),Path('runs')/sys.argv[1]/f'{i}-{mode}')





