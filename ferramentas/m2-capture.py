"""Generate a private window, convert on D3D11, force recovery and inspect the H.264 stream."""
import os,subprocess as sp,struct,json,re,ctypes as ct
from ctypes import wintypes as wt
from pathlib import Path
os.chdir(Path(__file__).resolve().parents[1])
base=Path(os.getenv('TEST_NATIVE','target/native'))
early=os.getenv('TEST_EARLY')=='1'
resize=os.getenv('TEST_RESIZE')=='1'
if resize:assert ct.windll.user32.SetProcessDpiAwarenessContext(ct.c_void_p(-4))
adapt=resize or os.getenv('TEST_ADAPT')=='1'
out=Path('evidencias/m2/resize' if resize else 'evidencias/m3' if adapt else 'evidencias/m2')
if early:
    assert resize
    out=out/'early'
legacy=os.getenv('TEST_BASELINE')=='1'
trial=os.getenv('TEST_TRIAL')
if trial:
    assert trial.isdigit() and adapt and not (early or resize)
    out=Path('evidencias/m2/transition')/trial
if legacy:assert trial
codec=os.getenv('TEST_CODEC','h264')
codec_id={'h264':1,'hevc':2,'av1':3}[codec]
profile=os.getenv('TEST_PROFILE')
if codec_id!=1:assert profile=='cycle'
cycle=profile=='cycle'
motion=os.getenv('TEST_MOTION')=='1'
if motion:assert cycle
seconds=6
if profile:
    assert profile in ('static','reopen','dynamic','cycle') and not (resize or trial or legacy)
    adapt=profile!='static'
    out=Path('evidencias/m2/profile')/profile
    if motion:out=out/'motion'/codec
    elif codec_id!=1:out=out/codec
    seconds=12
out.mkdir(parents=True,exist_ok=True)
env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
env.update(STREAM_NV12='1',STREAM_TRACE='1')
if profile=='reopen':env['STREAM_DYNAMIC_NVENC']='0'
scene=sp.Popen([base/('motion.exe' if motion else 'scene.exe')],env=env,stdout=sp.PIPE,stderr=sp.DEVNULL)
capture=None
try:
    hwnd=int(scene.stdout.readline())
    pid=wt.DWORD()
    ct.windll.user32.GetWindowThreadProcessId(wt.HWND(hwnd),ct.byref(pid))
    assert pid.value==scene.pid
    opts=f'hwnd={hwnd}:capture_cursor=0:max_framerate=120:width=-2:height=-2'
    video=Path('target/m2-resize.h264' if resize else 'target/m2-recovery.h264')
    if codec_id!=1:video=video.with_suffix('.hevc' if codec_id==2 else '.obu')
    with (out/'capture.log').open('wb') as log, video.open('wb') as f:
        capture=sp.Popen([base/'capture.exe','gfxcapture',opts,codec+'_nvenc','60','6000',str(seconds)],
            stderr=log,env=env,stdin=sp.PIPE,stdout=sp.PIPE)
        if early:
            capture.stdin.write(b'RB005500\n')
            capture.stdin.flush()
        assert capture.stdout.read(1)==bytes([codec_id])
        n=0
        while size:=capture.stdout.read(4):
            length=struct.unpack('<I',size)[0]
            assert 0 < length <= 8388608, (n,length)
            frame=capture.stdout.read(length)
            assert len(frame)==length
            f.write(frame)
            n+=1
            if resize and n in (75,150):
                w,h=(1280,720) if n==75 else (1920,1080)
                assert ct.windll.user32.SetWindowPos(wt.HWND(hwnd),None,0,0,w,h,0x16)
            if resize and n==165:
                capture.stdin.write(b'R')
                capture.stdin.flush()
            if resize and n==200:
                capture.stdin.write(b'B004')
                capture.stdin.flush()
            if adapt and n==205:
                capture.stdin.write(b'500\n' if resize else b'B004500\n')
                capture.stdin.flush()
            if cycle and n in (280,355,430,505):
                cmd={280:b'B006000\n',355:b'IB003000\n',430:b'B004500\n',505:b'B006000\n'}
                capture.stdin.write(cmd[n])
                capture.stdin.flush()
            if n in [33,110,174]:
                capture.stdin.write(b'R' if n==110 else b'I')
                capture.stdin.flush()
        assert capture.wait(6)==0
    log=(out/'capture.log').read_text(errors='replace')
    frames=json.loads(sp.check_output(['ffprobe','-v','error','-select_streams','v:0','-show_frames','-show_entries','frame=pict_type,width,height,key_frame','-of','json',video]))['frames']
    assert len(frames)==n and n>180
    assert all(x['width']==1920 and x['height']==1080 and x['pict_type']!='B' for x in frames)
    dimensions=re.findall(r'source_size=(\d+x\d+)',log)
    if resize:
        assert '1280x720' in dimensions and dimensions[-1]=='1920x1080', dimensions
    else:assert log.count('gpu_nv12=1')==2+int(adapt)+4*cycle
    if early:
        assert 'kbps=5500' in log and log.count('capture_restart=')>=2
    if adapt and not legacy:
        # A bitrate change must not reopen the capture device.
        assert len(dimensions)==1+log.count('capture_restart=')-int(early)
        assert 'source_size=' not in log.split('CAP 205 ')[1]
    assert log.count(' key=1')==2+cycle
    assert 'capture_restart=1' in log
    if adapt:assert 'kbps=4500' in log
    delays=sorted(1000*(float(b)-float(a)) for a,b in re.findall(r'CAP \d+ ([\d.]+) ([\d.]+)',log))
    # Multiple rebuilds before a submit can refer to the same frame.
    starts=sorted({int(i) for i in re.findall(r'next_frame=(\d+)',log)})
    if legacy:
        starts=[int(re.search(r'CAP (\d+) ',block)[1]) for block in log.split('generation=')[1:]]
    assert starts and starts[0]==1 and all(i<=n and frames[i-1]['key_frame'] for i in starts), starts
    selection='+'.join(f'eq(n\\,{i-1})' for i in starts)
    stripe=sp.check_output(['ffmpeg','-v','error','-i',video,'-vf',
        'select='+selection+',crop=1920:2:0:128,scale=in_color_matrix=bt709:in_range=tv,format=rgb24',
        '-fps_mode','passthrough','-f','rawvideo','-'])
    assert len(stripe)==len(starts)*1920*6
    colors=[(255,255,255),(255,255,0),(0,255,255),(0,255,0),(255,0,255),(255,0,0),(0,0,255)]
    errors=[]
    for j in range(len(starts)):
        errors.append(max(abs(stripe[j*1920*6+(k*275+137)*3+c]-v)
            for k,rgb in enumerate(colors) for c,v in enumerate(rgb)))
    assert max(errors)<=12, (starts,errors)
    ready=re.findall(r'capture_ready=\d+ frame=(\d+) gap_ms=([\d.]+) input=(\d+x\d+) output=(\d+x\d+)',log)
    if not legacy:assert [int(i) for i,*_ in ready]==starts
    assert all(s=='1920x1080' for *_,s in ready)
    gaps=[float(g) for _,g,_,_ in ready[1:]]
    if legacy:
        stamps=[float(x) for x in re.findall(r'CAP \d+ [\d.]+ ([\d.]+)',log)]
        gaps=[round(1000*(stamps[i-1]-stamps[i-2]),3) for i in starts[1:]]
    if cycle:
        assert re.findall(r'rate_update=(\w+)',log)==['dynamic','dynamic','reopen','dynamic','dynamic']
    elif profile and adapt:assert 'rate_update='+profile in log
    if trial:assert len(gaps)==2
    assert all(g>0 for g in gaps)
    result=dict(codec=codec,motion=motion,packet_gap_ms=gaps,generation_keys=starts,max_rgb_errors=errors,early_restart=early,source='synthetic WGC',frames=n,adapt=adapt,nv12=True,sizes=dimensions,restarts=log.count('capture_restart='),forced_idr=2+int(cycle),b_frames=0,
                keys=[i+1 for i,x in enumerate(frames) if x['key_frame']],
                encode_ms=[round(delays[int((n-1)*q)],4) for q in [.5,.95,.99]])
    if profile:
        import hashlib
        sizes=[int(x) for x in re.findall(r'converted=[\d.]+ bytes=(\d+)',log)]
        assert len(sizes)==n
        targets=[int(x) for x in re.findall(r'gpu_nv12=1 kbps=(\d+)',log)]
        assert len(targets)==len(starts)
        measured=[]
        for start,end,kbps in zip(starts,starts[1:]+[n+1],targets):
            assert end-start>=60
            rate=sum(sizes[end-61:end-1])*8/1000
            measured.append(rate)
        result.update(kbps=measured,target_kbps=targets,sha256=hashlib.sha256((base/'capture.exe').read_bytes()).hexdigest())
    if trial:
        import hashlib
        result.update(baseline=legacy,sha256=hashlib.sha256((base/'capture.exe').read_bytes()).hexdigest())
    (out/'capture.json').write_text(json.dumps(result,indent=2))
    print(result)
    if profile:
        mismatches=[(k,r) for k,r in zip(targets,measured) if abs(k-r)>=k*.05]
        assert not mismatches,mismatches
finally:
    for p in [capture,scene]:
        if p and p.poll() is None:p.kill();p.wait()


