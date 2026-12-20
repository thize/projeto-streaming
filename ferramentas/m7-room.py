"""Closed-room integration test with independent temporary certificates and synthetic video."""
import json,os,re,subprocess as sp,tempfile,time,threading,queue,signal,sys,shutil,uuid
if os.name=="nt": import psutil
from pathlib import Path
os.chdir(Path(__file__).resolve().parents[1])
exe=Path(os.getenv("M7_DIR","target/debug"))/"stream.exe"
jobs=[]
def start(*args):
    p=sp.Popen([exe,*args],env=env,stdin=sp.PIPE,stdout=sp.PIPE,stderr=sp.PIPE,text=True,encoding='utf8',errors='replace')
    p.lines=queue.Queue()
    def read():
        for s in p.stdout:p.lines.put(s.strip())
        p.lines.put(None)
    threading.Thread(target=read,daemon=True).start()
    jobs.append(p)
    return p
def line(p,timeout=8):
    msg=p.lines.get(timeout=timeout)
    if msg is None:
        print(p.stderr.read()[-900:])
        raise RuntimeError("unexpected termination")
    return msg
def send(p,text):
    p.stdin.write(text+'\n');p.stdin.flush()
def expect(msg,timeout=8):
    reply=line(host,timeout)
    if reply!=msg:raise AssertionError((msg,reply))
    print(msg,flush=True)
with tempfile.TemporaryDirectory(dir='target') as home:
    env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
    apple=sys.platform=="darwin"
    if apple:
        folder=Path(home).resolve()
        service="local.stream.test."+uuid.uuid4().hex
        exe=folder/"stream"
        shutil.copy2(Path(os.getenv("M7_DIR","target/release"))/"stream",exe)
        code=Path("macos/PeerVault.swift").read_text().replace("local.stream.pair.v1",service)
        (folder/"vault.swift").write_text(code)
        sp.run(["swiftc",folder/"vault.swift","-o",folder/"peer-vault"],check=True)
    env.update(LOCALAPPDATA=str(Path(home).resolve()),STREAM_SECONDS='14' if apple else '9',STREAM_ROOM_KBPS='30000')
    names=[]
    try:
        agent=start('agent','127.0.0.1:0')
        tokens={}
        names=['alpha','beta','viewer','gamma']
        lan=apple and '--lan' in sys.argv
        v6='--ipv6' in sys.argv
        assert not v6 or lan
        loop='[::1]' if v6 else '127.0.0.1'
        shared=loop+':4343'
        if lan:
            import base64
            # Same certificate, individual invitations, in a new test-only service.
            assert service.startswith("local.stream.test.") and service in code
            env.update(STREAM_ROOM_LAN='1',STREAM_UI_VIEW='1')
        for name in names:
            if lan and name!='alpha':
                seed=json.loads(sp.check_output([folder/'peer-vault','read','host-alpha.bin']))
                key=os.urandom(32)
                seed.update(key=list(key),grants='View' if name=='viewer' else 'Desktop')
                sp.run([folder/'peer-vault','add','host-'+name+'.bin'],input=json.dumps(seed).encode(),check=True)
                tokens[name]=tokens['alpha'].split('.')[0]+'.'+base64.urlsafe_b64encode(key).rstrip(b'=').decode()
                child=start('pair-import',name)
                send(child,tokens[name])
                assert child.wait(5)==0
                continue
            send(agent,'pair '+name+(' view' if name=='viewer' else ' play'))
            ticket=line(agent)
            assert ticket.startswith('pairing ')
            child=start('pair-import',name)
            tokens[name]=ticket.split()[1]
            send(child,tokens[name])
            assert child.wait(5)==0
        if lan and '--panel' in sys.argv:
            sp.run(['swiftc','macos/StreamAddress.swift','macos/Room.swift','macos/RoomTest.swift','-o',folder/'test-panel'],check=True)
            output=Path('runs/mac/rooms')
            output.mkdir(exist_ok=True,parents=True)
            sp.run([folder/'test-panel',exe,output.resolve(),loop],env=env,check=True,timeout=40)
            sys.exit(0)
        if apple and '--mobile' in sys.argv:
            platform,device=sys.argv[sys.argv.index('--mobile')+1:][:2]
            assert platform in ['ios','android']
            env.update(STREAM_FPS='60' if platform=='ios' else '30',STREAM_SECONDS='8' if platform=='ios' else '10')
            assert not v6 or platform=='ios'
            host=start('room','demo',shared,'alpha','beta')
            expect('slot alpha '+shared)
            expect('slot beta '+shared if lan else 'slot beta 127.0.0.1:4344')
            mobile=sp.Popen([sys.executable,'mobile/'+platform+'/smoke.py',device,'h264','--room']+(['--ipv6'] if v6 else []),stdin=sp.PIPE,text=True)
            jobs.append(mobile)
            send(mobile,tokens['alpha'])
            mobile.stdin.close()
            expect('joined alpha',45)
            expect('source-ready')
            time.sleep(1)
            send(host,'grant alpha');expect('controller alpha')
            time.sleep(2)
            send(host,'release');expect('observer-only')
            time.sleep(.6)
            send(host,'grant alpha');expect('controller alpha')
            send(host,'release');expect('observer-only')
            assert mobile.wait(22)==0
            assert host.wait(15)==0
            sys.exit(0)
        if apple and '--isolated' in sys.argv:
            # Test sinks measure only synthetic sources and retain no video.
            import array
            ffmpeg=shutil.which('ffmpeg')
            assert ffmpeg
            wrapper=folder/'ffmpeg'
            wrapper.write_text('''#!/bin/sh
if [ -z "$MEASURE" ]; then exec "$REAL_FFMPEG" "$@"; fi
if [ "$MEASURE" = "tone" ]; then
  exec "$REAL_FFMPEG" -nostdin -v error -xerror -i pipe:0 -map 0:a -ar 48000 -ac 1 -f s16le "$RESULT.pcm" -map 0:v -frames:v 1 -f image2 -c:v pgm "$RESULT.pgm"
fi
exec "$REAL_FFMPEG" -nostdin -v error -xerror -i pipe:0 -map 0:v -vf scale=1:1 -pix_fmt rgb24 -f rawvideo "$RESULT.rgb"
''')
            wrapper.chmod(0o700)
            env.update(REAL_FFMPEG=ffmpeg,PATH=str(folder)+os.pathsep+os.environ['PATH'],STREAM_SECONDS='8',STREAM_FPS='30',STREAM_LIMIT='6',STREAM_MAX_HEIGHT='720')
            env.pop('MEASURE',None)
            def host_for(mode,slots):
                host=start('isolated',mode,shared if lan else '127.0.0.1:0',*slots)
                addresses={}
                for arg in slots:
                    name=arg.split('=')[0]
                    addresses[name]=re.fullmatch('slot '+name+' ('+re.escape(loop)+r':\d+)',line(host))[1]
                return host,addresses
            def receiver(name,measure):
                env.update(MEASURE=measure,RESULT=str(folder/name))
                p=start('paired-verify',addresses[name],name)
                del env['MEASURE']
                expect('joined '+name)
                return p
            def stats(p):
                assert p.wait(20)==0,p.stderr.read()[-600:]
                data=json.loads(line(p))
                assert data['lost']==0 and data['delivered']>0
                assert 'controle_ativo=true' not in p.stderr.read()
                return data
            env['STREAM_ROOM_KBPS']='8000'
            denied=start('isolated','demo','127.0.0.1:0','alpha','beta')
            assert denied.wait(4)!=0 and 'orçamento' in denied.stderr.read()
            env['STREAM_ROOM_KBPS']='30000'
            host,addresses=host_for('demo',names)
            first=receiver('alpha','tone')
            second=receiver('beta','tone')
            slow=receiver('viewer','tone')
            other=receiver('gamma','tone')
            send(host,'grant alpha');expect('denied')
            time.sleep(.65)
            os.kill(slow.pid,signal.SIGSTOP)
            result={'budget_denied':True,'control_denied':True}
            try:
                send(host,'revoke gamma');expect('revoked gamma')
                result['alpha']=stats(first)
                result['beta']=stats(second)
            finally:
                os.kill(slow.pid,signal.SIGCONT)
            assert other.wait(12)!=0
            assert host.wait(12)==0
            for name,width,tone in [('alpha',640,440),('beta',704,550)]:
                with (folder/(name+'.pgm')).open('rb') as f:
                    assert f.readline()==b'P5\n' and f.readline().split()==[str(width).encode(),b'360']
                pcm=array.array('h',(folder/(name+'.pcm')).read_bytes())
                assert len(pcm)>=7*48000,len(pcm)
                samples=pcm[4800:-4800]
                hz=sum(a<=0<b for a,b in zip(samples,samples[1:]))*48000/len(samples)
                assert abs(hz-tone)<2,hz
                result[name].update(width=width,hz=round(hz,2))
            result.update(slow_viewer_paused=True,revoked=True)
            print(result,flush=True)
            if '--capture' in sys.argv:
                os.symlink((Path(os.getenv('M7_DIR','target/release'))/'screen-host').resolve(),folder/'screen-host')
                sp.run(['swiftc','macos/IsolatedWindow.swift','-o',folder/'sample'],check=True)
                for color in ('red','blue'): shutil.copy2(folder/'sample',folder/color)
                panels=[sp.Popen([folder/color,color]) for color in ('red','blue')]
                jobs.extend(panels)
                time.sleep(1)
                host,addresses=host_for('apps',[f'alpha={panels[0].pid}',f'beta={panels[1].pid}'])
                def diagnostic(server):
                    for s in server.stderr: print(s.rstrip()[:220],flush=True)
                threading.Thread(target=diagnostic,args=(host,),daemon=True).start()
                red=receiver('alpha','color')
                blue=receiver('beta','color')
                for name,p,channel in [('alpha',red,0),('beta',blue,2)]:
                    data=stats(p)
                    values=(folder/(name+'.rgb')).read_bytes()
                    assert len(values)>=30
                    rgb=[round(sum(values[i::3])*3/len(values),2) for i in range(3)]
                    print(name,rgb,flush=True)
                    assert rgb[channel] > rgb[2-channel]+3,rgb
                    result[name+'_app']=dict(data,mean_rgb=rgb)
                assert host.wait(10)==0
            Path('runs/mac/isolated.json').write_text(json.dumps(result,indent=2))
            sys.exit(0)
        host=start('room','demo',shared if lan else '127.0.0.1:0',*names)
        addresses={}
        for name in names:
            addresses[name]=re.fullmatch('slot '+name+' ('+re.escape(loop)+r':\d+)',line(host))[1]
        if lan:
            assert set(addresses.values())=={shared}
            import socket
            with socket.socket(socket.AF_INET6 if v6 else socket.AF_INET,socket.SOCK_DGRAM) as lookup:
                lookup.settimeout(2)
                lookup.sendto(b'STREAM-CERT-1',('::1' if v6 else '127.0.0.1',4344))
                assert lookup.recv(4096).startswith(b'STREAM-CERT-1'+bytes([1]))
        def connect(name):
            p=start('paired-verify',addresses[name],name)
            expect('joined '+name)
            return p
        def grant(name):
            send(host,'grant '+name);expect('controller '+name)
        a=connect('alpha')
        expect('source-ready')
        grant('alpha')
        time.sleep(1.25)
        if lan:
            repeat=start('paired-verify',addresses['alpha'],'alpha')
            assert repeat.wait(6)!=0
            print('duplicate refused',flush=True)
        b=connect('beta')
        c=connect('viewer')
        send(host,'grant viewer');expect('denied')
        grant('beta')
        send(host,'revoke beta')
        expect('revoked beta')
        expect('observer-only')
        expect('left beta')
        assert b.wait(6)!=0
        grant('alpha')
        # Suspend only this script's own verification child while requesting a grant.
        delayed=connect('gamma')
        time.sleep(1.1)
        if apple: os.kill(delayed.pid,signal.SIGSTOP)
        else:
            child=psutil.Process(delayed.pid)
            child.suspend()
        try:
            began=time.monotonic()
            send(host,'grant gamma')
            expect('controller alpha')
            restore_ms=round((time.monotonic()-began)*1000)
            assert 1450<=restore_ms<3000
        finally:
            if apple: os.kill(delayed.pid,signal.SIGCONT)
            else: child.resume()
        time.sleep(.3)
        send(host,'release');expect('observer-only')
        grant('alpha')
        assert host.wait(18)==0
        result=dict(failed_handoff_restored_ms=restore_ms,source_count=1,observer_denied=True,revoked=True,restored=True)
        for name,p in [('alpha',a),('viewer',c)]:
            assert p.wait(5)==0,p.stderr.read()[-600:]
            stats=json.loads(line(p))
            assert stats['delivered']>400 and stats['lost']==0
            log=p.stderr.read()
            assert ('controle_ativo=true' in log)==(name=='alpha')
            result[name]=stats
        print(result)
        Path('runs/mac/room.json' if apple else 'evidencias/m7/room.json').write_text(json.dumps(result,indent=2))
    finally:
        for p in reversed(jobs):
            if p.poll() is None:p.kill()
            p.wait()
        if apple:
            for name in names:
                for role in ("client","host"):
                    sp.run([folder/"peer-vault","delete",f"{role}-{name}.bin"],check=True)
