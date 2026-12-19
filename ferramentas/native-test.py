"""Use a pre-encoded local fixture. No external player or encoder during playback."""
import os,sys,subprocess as sp,re,time,json
from pathlib import Path
root=Path(__file__).resolve().parents[1]
exe=root/'target'/os.getenv('PROFILE','debug')/'stream.exe'
runs=root/'runs'/'native'
runs.mkdir(parents=True,exist_ok=True)
def fixture(codec,rate):
    p=runs/f'{codec}-{rate}.ts'
    container='matroska' if codec=='av1' else 'mpegts'
    sp.run(['ffmpeg','-nostdin','-v','error','-y','-f','lavfi','-i',f'testsrc2=size=1920x1080:rate={rate}',
        '-frames:v',str(rate*3),'-c:v',codec+'_nvenc','-b:v','12M','-g',str(rate),'-bf','0',
        '-color_range','tv','-colorspace','bt709','-f',container,str(p)],check=True)
    return p
def check(codec,rate,delay,vsync):
    p=fixture(codec,rate)
    env={k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
    env.update(STREAM_DELAY_MS=str(delay),STREAM_VSYNC=str(vsync))
    if codec=='av1':env['STREAM_CONTAINER_MKV']='1'
    data=p.read_bytes()
    offsets=json.loads(sp.check_output(['ffprobe','-loglevel','error','-show_packets','-show_entries','packet=pos','-of','json',p]))['packets']
    positions=[int(frame['pos']) for frame in offsets]
    positions[0]=0
    positions.append(len(data))
    assert len(positions)==rate*3+1
    proc=sp.Popen([exe,'native-sink'],stdin=sp.PIPE,stderr=sp.PIPE,env=env)
    t=time.monotonic()
    try:
        for i in range(3*rate):
            proc.stdin.write(data[positions[i]:positions[i+1]])
            proc.stdin.flush()
            time.sleep(max(0,t+(i+1)/rate-time.monotonic()))
        proc.stdin.close()
        proc.wait(10)
    except BrokenPipeError:proc.wait(5)
    finally:
        if proc.poll() is None:proc.kill()
    log=proc.stderr.read().decode(errors='replace')
    print(codec,rate,delay,vsync,log[-700:],flush=True)
    report=dict(codec=codec,rate=rate,delay=delay,vsync=vsync,exit=proc.returncode,log=log[-700:])
    (runs/f'{codec}-{rate}-{delay}-{vsync}.json').write_text(json.dumps(report,indent=2))
    assert proc.returncode==0 and 'client=1920x1080' in log and 'surface=d3d11va' in log
    decoded,shown,drops=map(int,re.search(r'decoded=(\d+) presented=(\d+) superseded=(\d+)',log).groups())
    assert decoded==3*rate==shown+drops and shown>0
    if delay:assert drops>0
if __name__=='__main__':
    if len(sys.argv)==1:check('h264',60,0,0)
    else:
        for args in [('h264',60,0,0),('h264',60,0,1),('h264',60,40,0),('hevc',60,0,0),('av1',60,0,0),('h264',120,0,0),('h264',144,0,0)]:
            try:check(*args)
            except Exception as error:print('Failed',args,str(error),flush=True)

