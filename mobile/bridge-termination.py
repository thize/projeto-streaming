"""Teste macOS da ABI C release com mídia real de uma cena sintética."""
import collections
import ctypes as c
import hashlib
import json
import os
import platform
from pathlib import Path
import re
import select
import socket
import subprocess
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
LIB = ROOT / 'target/release/libstream_mobile.a'
HOST = ROOT / 'target/release/stream'
EVENT = c.CFUNCTYPE(c.c_int32, c.c_void_p, c.c_int32, c.c_void_p, c.c_int32)


def load(path):
    opus = subprocess.check_output(['pkg-config','--libs','opus'], text=True).split()
    subprocess.run(["clang","-mmacosx-version-min="+platform.mac_ver()[0],"-dynamiclib",'-Wl,-force_load,'+str(LIB),
                    '-framework','Security','-framework','CoreFoundation',
                    '-framework','SystemConfiguration',*opus,'-o',path], check=True)
    abi = c.CDLL(str(path))
    abi.stream_new.restype = c.c_void_p
    abi.stream_new.argtypes = []
    abi.stream_run.argtypes = [c.c_void_p,c.c_char_p,c.c_char_p,c.c_void_p,EVENT]
    for fn in (abi.stream_stop,abi.stream_free):
        fn.argtypes = [c.c_void_p]
        fn.restype = None
    abi.stream_run.restype = None
    return abi


def trial(abi, mode, keep):
    env = {k:v for k,v in os.environ.items() if not k.startswith('STREAM_')}
    env.update(STREAM_RELIABLE='1', STREAM_SECONDS='2' if mode=='normal' else '12')
    counts = collections.Counter()
    errors = []
    tail = collections.deque(maxlen=2)
    retry = []
    returned = threading.Event()
    ready = threading.Event()

    @EVENT
    def event(_, kind, data, size):
        counts['late' if returned.is_set() else str(kind)] += 1
        tail.append(kind)
        if kind == 23:
            retry.append(c.string_at(data,size).decode(errors='replace'))
        if kind == 8:
            errors.append(c.string_at(data,size).decode(errors='replace'))
        if counts['5'] >= 8:
            ready.set()
        return 0

    keep.append((event,counts))
    with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as proxy:
        proxy.bind(('127.0.0.1',0))
        addr = f'127.0.0.1:{proxy.getsockname()[1]}'.encode()
        host = subprocess.Popen([HOST,'host','demo','127.0.0.1:0'],env=env,
                                stdout=subprocess.PIPE,stderr=subprocess.DEVNULL)
        session = abi.stream_new()
        worker = None
        try:
            if not select.select([host.stdout],[],[],5)[0]:
                raise TimeoutError('host')
            port = int(re.match(rb'Host 127\.0\.0\.1:(\d+) / demo',host.stdout.readline())[1])
            server = ('127.0.0.1',port)
            invite = host.stdout.readline().strip()

            if mode == 'invalid_invite':
                invite = b'invalid'

            def run():
                abi.stream_run(session,addr,invite,None,event)
                returned.set()

            worker = threading.Thread(target=run)
            worker.start()
            start = time.monotonic()
            action = peer = None
            drops = 0
            while not returned.is_set():
                now = time.monotonic()
                if now-start > 50:
                    raise TimeoutError(mode)
                if action is None and ready.is_set() and mode!='normal':
                    action = now
                    if mode!='loss':
                        abi.stream_stop(session)
                if not select.select([proxy],[],[],0.005)[0]:
                    continue
                packet,source = proxy.recvfrom(65536)
                if source[0]!='127.0.0.1':
                    continue
                if source!=server and peer is None:
                    peer=source
                if source not in (server,peer) or peer is None:
                    continue
                if action and mode in ('loss','cancel_offline'):
                    drops+=1
                    continue
                proxy.sendto(packet,peer if source==server else server)
            elapsed = round((time.monotonic()-(action or start))*1000)
            worker.join()
            abi.stream_free(session)
            session = None
            host_exit = host.wait(5) if mode in ('normal','cancel') else host.poll()
            return dict(mode=mode, events=counts, errors=errors, dropped=drops,
                        last_events=list(tail), retry=retry,
                        return_ms_since_action_or_start=elapsed, host_exit_at_check=host_exit)
        finally:
            if session:
                abi.stream_stop(session)
                if worker:
                    worker.join()
                abi.stream_free(session)
            if host.poll() is None:
                host.terminate()
            host.wait()


def main(tmp):
    abi = load(tmp/'bridge.dylib')
    keep = []
    trials = []
    for mode in ('normal','cancel','cancel_offline','invalid_invite','loss'):
        trials.append(trial(abi,mode,keep))
    time.sleep(.5)
    for t in trials:
        m = t['mode']
        e = t['events']
        transport_failure = m == 'loss'
        retry_ok = (e['23'] == int(transport_failure)
                    and t['retry'] == (['retry'] if transport_failure else [])
                    and (not transport_failure or t['last_events'] == [23, 8]))
        if m == 'invalid_invite':
            t['passed'] = retry_ok and e['late']==0 and e['4']==0 and e['5']==0 and e['8']==1
            continue
        t['passed'] = (retry_ok and e['4']==1 and e['5']>=8 and e['8']==int(transport_failure)
                       and e['late']==0
                       and (t['dropped']>0 if m in ('cancel_offline','loss') else t['host_exit_at_check']==0)
                       and (not m.startswith('cancel') or t['return_ms_since_action_or_start']<2000))
    print(json.dumps(dict(sha256={p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in (LIB,HOST)},
                          note='ABI C macOS. Loopback QUIC. Eventos 4 sessão, 5 vídeo e 8 erro. Evento 23 retry imediatamente antes de 8 somente na queda de transporte. Corte após 8 quadros. Observação de callbacks por pelo menos 500 ms após liberação.',
                          trials=trials),ensure_ascii=False,indent=2))
    return int(not all(t['passed'] for t in trials))


if __name__=='__main__':
    with tempfile.TemporaryDirectory() as tmp:
        raise SystemExit(main(Path(tmp)))
