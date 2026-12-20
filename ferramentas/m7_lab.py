"""Loopback-only test transport. No listeners on LAN, DNS or third-party forwarding.
The TURN subset joins temporary allocations within one Python process.
It cannot connect to arbitrary peer addresses. Only synthetic fixtures are accepted.
"""
import socket,select,struct,hmac,hashlib,secrets,heapq,time,random,zlib,os,subprocess as sp,json,re
from pathlib import Path
from collections import Counter
from struct import pack,unpack
ROOT=Path(__file__).resolve().parents[1]
os.chdir(ROOT)
LOCAL='127.0.0.1'
MAGIC=0x2112a442
def attr(t,v):
    return pack('!HH',t,len(v))+v+bytes(-len(v)%4)
def address(port):
    return pack('!HHI',1,port^(MAGIC>>16),0x7f000001^MAGIC)
def packet(t,tx,body,key=None):
    def header(n):return pack('!HHI',t,n,MAGIC)+tx
    if key:body+=attr(8,hmac.digest(key,header(len(body)+24)+body,'sha1'))
    raw=header(len(body)+8)+body
    return raw+attr(0x8028,pack('!I',zlib.crc32(raw)^0x5354554e))
class Lab:
    def __init__(self,delay,loss,server=None):
        self.sock=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)
        self.sock.bind((LOCAL,0))
        self.local_sources={LOCAL}
        self.port=self.sock.getsockname()[1]
        self.queue=[]
        self.loss=loss
        self.delay=delay
        self.sequence=0
        self.rng=random.Random(42)
        self.stats=Counter()
        self.server=server
        self.client=None
        self.alloc={}
        self.auth=secrets.token_hex(16).encode()
        self.nonce=secrets.token_hex(16).encode()
        self.key=hashlib.md5(b'lab:local:'+self.auth).digest()
        self.channels={}
        self.permissions=set()
        self.tail={}
    def send(self,buf,to):
        assert to[0] in self.local_sources
        self.sock.sendto(buf,to)
    def deliver(self,data,dst):
        self.stats['datagrams']+=1
        self.stats['bytes']+=len(data)
        if self.rng.random()<self.loss:
            self.stats['discarded']+=1;return
        if len(self.queue)>=1024:
            self.stats['overflow']+=1;return
        self.sequence+=1
        self.tail[dst]=max(time.monotonic(),self.tail.get(dst,0))+len(data)*8/20000000
        heapq.heappush(self.queue,(self.tail[dst]+self.delay/2000,self.sequence,data,dst))
    def forward(self,source,peer,value):
        if not value or len(value)>16384 or source not in self.permissions:return
        dst=next((s for s,a in self.alloc.items() if a==peer and s!=source),None)
        if not dst or dst not in self.permissions:return
        ch=self.channels.get((dst,self.alloc[source]))
        if ch:buf=pack('!HH',ch,len(value))+value
        else:buf=packet(0x17,secrets.token_bytes(12),attr(0x12,self.alloc[source])+attr(0x13,value))
        self.deliver(buf,dst)
    def turn(self,b,src):
        if len(b)<4:return
        t,n=unpack('!HH',b[:4])
        if 0x4000<=t<=0x7fff:
            if n>len(b)-4:return
            for (client,peer),ch in self.channels.items():
                if client==src and t==ch:self.forward(src,peer,b[4:4+n]);return
            return
        if n+20!=len(b) or b[4:8]!=pack('!I',MAGIC):return
        tx=b[8:20];a={};i=20;valid=False
        while i+4<=len(b):
            k,size=unpack('!HH',b[i:i+4])
            if i+4+size>len(b):return
            v=b[i+4:i+4+size]
            if k==8:
                raw=b[:2]+pack('!H',i+4)+b[4:i]
                valid=hmac.compare_digest(v,hmac.digest(self.key,raw,'sha1'))
                break
            a[k]=v;i+=4+((size+3)//4)*4
        self.stats['method_'+str(t)]+=1
        if t==1:
            self.send(packet(0x101,tx,attr(0x20,address(src[1]))),src);return
        if t==0x16:
            if src in self.alloc:self.forward(src,a.get(0x12),a.get(0x13))
            return
        if t not in (3,4,8,9):return
        if not valid or a.get(6)!=b'lab' or a.get(0x14)!=b'local' or a.get(0x15)!=self.nonce:
            if t==3:
                self.send(packet(0x113,tx,attr(9,b'\0\0\x04\x01Unauthorized')+attr(0x14,b'local')+attr(0x15,self.nonce)),src)
            return
        body=b''
        if t==3:
            if len(self.alloc)>=32 and src not in self.alloc:return
            self.alloc.setdefault(src,address(57000+len(self.alloc)))
            body=attr(0x16,self.alloc[src])+attr(0x20,address(src[1]))+attr(13,pack('!I',600))
        elif src not in self.alloc:return
        elif t==4:body=attr(13,a.get(13,pack('!I',600)))
        else:
            peer=a.get(0x12)
            if peer not in self.alloc.values():
                self.stats['unknown_peer']+=1;return
            self.permissions.add(src)
            if t==9 and len(a.get(12,b''))==4:self.channels[src,peer]=unpack('!H',a[12][:2])[0]
        self.send(packet(t+0x100,tx,body,self.key),src)
    def pump(self,child,seconds=50):
        until=time.monotonic()+seconds
        try:
            while child.poll() is None:
                now=time.monotonic()
                if now>until:raise TimeoutError('lab timeout')
                while self.queue and self.queue[0][0]<=now:
                    _,_,data,dst=heapq.heappop(self.queue)
                    self.send(data,dst)
                wait=max(0,self.queue[0][0]-now) if self.queue else .02
                if select.select([self.sock],[],[],min(wait,.02))[0]:
                    try:data,src=self.sock.recvfrom(65535)
                    except ConnectionResetError:continue
                    if src[0] not in self.local_sources:
                        self.stats['other_source']+=1;continue
                    if not self.server:self.turn(data,src)
                    else:
                        if src!=self.server and not self.client:self.client=src
                        if src in (self.server,self.client):
                            self.deliver(data,self.client if src==self.server else self.server)
            assert child.returncode==0
        finally:
            self.sock.close()
            if child.poll() is None:child.kill();child.wait()
def run(web,delay,loss):
    env={k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
    env.update(STREAM_SECONDS='12',STREAM_KBPS='2500',STREAM_FPS='30',STREAM_RELIABLE='1')
    exe=(Path('target')/os.getenv('PROFILE','distribution')/('stream.exe' if os.name=='nt' else 'stream'))
    if web:
        lab=Lab(delay,loss)
        env.update(STREAM_TURN='turn:127.0.0.1:'+str(lab.port)+'?transport=udp',STREAM_TURN_USER='lab',STREAM_TURN_PASSWORD=lab.auth.decode(),STREAM_RELAY_ONLY='1')
        with sp.Popen(['node','web/lab.mjs'],env=env,stdout=sp.PIPE) as client:
            try:lab.pump(client)
            finally:print('allocations',len(lab.alloc),'channels',len(lab.channels),dict(lab.stats),flush=True)
            metrics=json.loads(client.stdout.read())
            assert 2<=len(lab.alloc)<=8 and metrics['relay'] and metrics['decoded']>0
    else:
        with sp.Popen([exe,'host','demo','127.0.0.1:0'],env=env,stdout=sp.PIPE,stderr=sp.DEVNULL) as server:
            try:
                port=int(re.match(rb'Host 127\.0\.0\.1:(\d+) ',server.stdout.readline())[1])
                lab=Lab(delay,loss,(LOCAL,port))
                with sp.Popen([exe,'verify',f'127.0.0.1:{lab.port}'],env=env,stdin=sp.PIPE,stdout=sp.PIPE,stderr=sp.PIPE) as client:
                    client.stdin.write(server.stdout.readline());client.stdin.close();client.stdin=None
                    start=time.monotonic()
                    lab.pump(client)
                    metrics=json.loads(client.stdout.read())
                    metrics['elapsed_s']=round(time.monotonic()-start,3)
                    metrics['rtt_reports']=len(re.findall(rb' ms RTT ',client.stderr.read()))
                    assert metrics['lost']==0 and server.wait(5)==0
            finally:
                if server.poll() is None:server.kill()
    return dict(transport='webrtc' if web else 'quic',configured_rtt_ms=delay,loss=loss,seed=42,wire=dict(lab.stats),result=metrics)
if __name__=='__main__':
    out=Path(os.getenv('REPORT_DIR','evidencias/m7'))
    out.mkdir(exist_ok=True,parents=True)
    for delay,loss in [(0,0),(30,0.01)]:
        for web in [True,False]:
            row=run(web,delay,loss)
            print(row,flush=True)
            (out/f"lab-{row['transport']}-{delay}.json").write_text(json.dumps(row,indent=2))
