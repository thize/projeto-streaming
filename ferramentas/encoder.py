"""Measure raw frame submission to receipt of compressed packet checksum.
Includes pipe overhead. No screen content, device identifiers or video saved.
"""
import ctypes, json, math, time, hashlib, subprocess as sp, threading, argparse
from pathlib import Path
root=Path(__file__).resolve().parents[1]
cache=root/'runs'/'encoder-cache'
def fingerprint(settings):
    return hashlib.sha256(json.dumps(settings,sort_keys=True).encode()).hexdigest()
def decide(values,budget):
    arr=sorted(values)
    def p(q):return round(arr[math.ceil(len(arr)*q)-1],3)
    return dict(p50=p(.5),p95=p(.95),p99=p(.99),accepted=p(.99)<=budget and len(arr)>=180)
def bench(codec,fps,w,h,refresh,low_delay=False):
    gpu=sp.check_output(['powershell.exe','-NoProfile','-NonInteractive','-Command','Get-CimInstance Win32_VideoController -ErrorAction Stop | Select-Object Name, DriverVersion, CurrentHorizontalResolution, CurrentVerticalResolution, CurrentRefreshRate | ConvertTo-Json -Compress'],text=True,timeout=10).strip()
    if not gpu:raise RuntimeError('GPU identity unavailable')
    ffmpeg=sp.check_output(['ffmpeg','-version'],text=True).splitlines()[0]
    user=ctypes.windll.user32;user.SetProcessDPIAware()
    user.GetDC.restype=ctypes.c_void_p
    user.ReleaseDC.argtypes=[ctypes.c_void_p,ctypes.c_void_p]
    ctypes.windll.gdi32.GetDeviceCaps.argtypes=[ctypes.c_void_p,ctypes.c_int]
    dc=user.GetDC(0)
    try:
        screen=[user.GetSystemMetrics(0),user.GetSystemMetrics(1),ctypes.windll.gdi32.GetDeviceCaps(dc,116)]
    finally:user.ReleaseDC(0,dc)

    options=["-c:v",codec,"-bf","0","-g",str(fps),"-b:v","12M"]
    backend=codec.split("_")[-1]
    if backend=="nvenc":
        options+=["-preset","p2","-tune","ull","-zerolatency","1"]
        if low_delay:options+=["-delay","0","-surfaces","4","-rc-lookahead","0"]
    elif backend=="qsv":options+=["-async_depth","1"]
    elif backend=="amf":options+=["-usage","ultralowlatency"]
    elif backend=="mf":options+=["-hw_encoding","1"]
    elif codec=="libx264":options+=["-preset","ultrafast","-tune","zerolatency","-pix_fmt","yuv420p"]
    else:raise ValueError("unsupported backend")
    config=dict(gpu=gpu,screen=screen,ffmpeg=ffmpeg,fps=fps,width=w,height=h,options=options,revision=2)
    key=fingerprint(config)
    cache.mkdir(exist_ok=True,parents=True)
    path=cache/(key+'.json')
    if path.exists() and not refresh:
        return json.loads(path.read_text())
    sample=sp.check_output(['ffmpeg','-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate={fps}','-frames:v','12','-pix_fmt','nv12','-f','rawvideo','pipe:1'])
    size=w*h*3//2
    frames=[sample[i*size:(i+1)*size] for i in range(12)]
    cmd=['ffmpeg','-nostdin','-loglevel','error','-probesize','32','-analyzeduration','0','-f','rawvideo','-pix_fmt','nv12','-video_size',f'{w}x{h}','-framerate',str(fps),'-i','pipe:0',*options,'-flush_packets','1','-f','framecrc','pipe:1']
    p=sp.Popen(cmd,stdin=sp.PIPE,stdout=sp.PIPE)
    arrival={};submitted={}
    def consume():
        for line in iter(p.stdout.readline,b''):
            if line.startswith(b'#'):continue
            parts=line.split(b',')
            arrival[int(parts[2])]=time.perf_counter()
    reader=threading.Thread(target=consume,daemon=True)
    reader.start()
    watchdog=threading.Timer(25,p.kill);watchdog.start()
    try:
        for i in range(240):
            start=time.perf_counter()
            submitted[i]=start
            p.stdin.write(frames[i%len(frames)])
            p.stdin.flush()
            time.sleep(max(0,start+1/fps-time.perf_counter()))
        p.stdin.close()
        assert p.wait(timeout=5)==0
        reader.join(3)
    finally:
        watchdog.cancel()
        if p.poll() is None:p.kill()
    if len(arrival)!=240:raise RuntimeError("incomplete packet count")
    ms=[(arrival[i]-submitted[i])*1000 for i in range(60,240)]
    if min(ms)<0:raise RuntimeError("unexpected reorder")
    report=dict(config=config,checksum=key,unit="ms",warmup=60,samples=180,budget_ms=1000/fps,**decide(ms,1000/fps))
    path.write_text(json.dumps(report,indent=2))
    return report
if __name__=="__main__":
    assert not decide([4]*177+[42]*3,16.67)["accepted"]
    assert fingerprint({"driver":"1"})!=fingerprint({"driver":"2"})
    parser=argparse.ArgumentParser()
    parser.add_argument("--low-delay",action="store_true")
    parser.add_argument("--refresh",action="store_true")
    parser.add_argument("--fps",type=int,choices=[60,120,144],default=60)
    args=parser.parse_args()
    for codec in ["h264_nvenc","hevc_nvenc","av1_nvenc"]:
        report=bench(codec,args.fps,1920,1080,args.refresh,args.low_delay)
        print(codec,report['p99'],report['accepted'],flush=True)


