"""Same compressed frames, same QPC clock. Replay TS input at 60 Hz."""
import csv,json,os,re,subprocess as sp,time
from statistics import median
from pathlib import Path

os.chdir(Path(__file__).resolve().parents[2])
work=Path('target/lat-stages')
dest=Path('evidencias/latency')
dest.mkdir(parents=True,exist_ok=True)
rows=[]
for length,parse in [(0,True),(1,True),(1,False)]:
    label='legacy' if not length else 'pes' if parse else 'direct'
    ts=work/(label+'.ts')
    sp.run(['ffmpeg','-y','-v','error','-i','runs/native/h264-60.ts','-map','0:v','-c:v','copy',
            '-muxdelay','0','-omit_video_pes_length',str(1-length),'-f','mpegts',ts],check=True)
    packets=json.loads(sp.check_output(['ffprobe','-v','error','-select_streams','v:0','-show_packets',
        '-show_entries','packet=pts,pos,size','-of','json',ts]))['packets']
    data=ts.read_bytes()
    pos=[int(f['pos']) for f in packets]+[len(data)]
    pos[0]=0
    assert len(packets)==180 and all(b>a for a,b in zip(pos,pos[1:]))
    env={k:v for k,v in os.environ.items() if not k.startswith(('STREAM_','AB_'))}
    if not parse: env['STREAM_DIRECT_TS']='1'
    path=work/(label+'.txt')
    sent={}
    with path.open('w') as log:
        proc=sp.Popen([work/'target/stream.exe','native-sink'],stdin=sp.PIPE,stderr=log,env=env)
        try:
            start=time.perf_counter()
            for i,f in enumerate(packets):
                time.sleep(max(0,start+i/60-time.perf_counter()))
                pts=int(f['pts'])
                sent[pts]=time.perf_counter()
                proc.stdin.write(data[pos[i]:pos[i+1]])
                proc.stdin.flush()
            proc.stdin.close()
            assert proc.wait(timeout=12)==0
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
    log=path.read_text(errors='replace')
    def stamps(key):
        return {int(k):float(t) for k,t in re.findall(r'^'+key+r' (-?\d+) ([\d.]+)',log,re.M)}
    demux=stamps('PACKET')
    decoded=stamps('OUTPUT')
    display={int(k):(float(a),float(b)) for k,a,b in re.findall(r'^DISPLAY (-?\d+) ([\d.]+) ([\d.]+)',log,re.M)}
    assert len(sent)==180 and sent.keys()==demux.keys()==decoded.keys(),(label,len(sent),len(demux),len(decoded))
    series=[]
    for i,f in enumerate(packets[60:-3],60):
        pt=int(f['pts'])
        if pt not in display: continue
        a,b=display[pt]
        ts=[sent[pt],demux[pt],decoded[pt],a,b]
        elapsed=[round(1000*(y-x),4) for x,y in zip(ts,ts[1:])]
        assert min(elapsed)>=0
        rows.append([label,i,pt,f['size'],*elapsed])
        series.append(elapsed)
    assert len(series)>=110
    print(label,len(series),[median(col) for col in zip(*series)],flush=True)
with (dest/'stages.csv').open('w',newline='') as f:
    writer=csv.writer(f)
    writer.writerow(['profile','frame','pts','size','pipe_to_demux_ms','decode_submit_ms','queue_and_blit_ms','present_call_ms'])
    writer.writerows(rows)

