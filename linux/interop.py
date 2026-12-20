"""Forward one QUIC loopback pair through a private virtio port. No NIC, no IP routing."""
import os
import select
import socket
import subprocess as sp
import time
from contextlib import ExitStack


def run(vm_command, executable, log, mode):
    assert mode in ("linux-host", "mac-host")
    env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
    env.update(STREAM_RELIABLE="1",STREAM_SECONDS="5",STREAM_FPS="30")
    end=time.monotonic()+65
    def remaining():
        left=end-time.monotonic()
        if left<=0: raise TimeoutError("Guest did not finish")
        return left

    with ExitStack() as stack:
        def spawn(args,**kwargs):
            child=sp.Popen(args,**kwargs)
            def cleanup():
                if child.poll() is None:
                    child.kill()
                child.wait()
            stack.callback(cleanup)
            return child
        to_guest,writer=os.pipe()
        reader,from_guest=os.pipe()
        stream=stack.enter_context(os.fdopen(reader,"rb",buffering=0))
        output=stack.enter_context(os.fdopen(writer,"wb",buffering=0))
        try:
            vm=spawn([*vm_command,str(to_guest),str(from_guest)],pass_fds=(to_guest,from_guest),
                     stderr=sp.STDOUT,stdout=log)
        finally:
            os.close(to_guest)
            os.close(from_guest)
        def exact(n):
            data=bytearray()
            while len(data)<n:
                if not select.select([stream],[],[],remaining())[0]: raise TimeoutError()
                part=stream.read(n-len(data))
                if not part: raise EOFError("Guest disconnected")
                data.extend(part)
            return bytes(data)
        def recv():
            size=int.from_bytes(exact(2),"big")
            assert size<=4096
            return exact(size)
        def send(data):
            assert len(data)<=4096
            msg=len(data).to_bytes(2,"big")+data
            while msg:
                msg=msg[output.write(msg):]
        assert recv()==b"ready"
        send(mode.encode())
        udp=stack.enter_context(socket.socket(socket.AF_INET,socket.SOCK_DGRAM))
        udp.bind(("127.0.0.1",0))
        udp.settimeout(min(25,remaining()))
        if mode=="mac-host":
            peer=spawn([executable,"host","demo","127.0.0.1:0"],env=env,stdout=sp.PIPE,stderr=log)
            dest=peer.stdout.readline().split()[1]
            assert dest.startswith(b"127.0.0.1:")
            udp.connect(("127.0.0.1",int(dest.split(b":")[1])))
            send(peer.stdout.readline().strip())
        else:
            invitation=recv()
            peer=spawn([executable,"verify","127.0.0.1:"+str(udp.getsockname()[1])],
                       env=env,stdin=sp.PIPE,stderr=log,stdout=log)
            peer.stdin.write(invitation+b"\n")
            peer.stdin.close()
            data,addr=udp.recvfrom(4096)
            assert addr[0]=="127.0.0.1"
            udp.connect(addr)
            send(data)
        # A queued ICMP error can wake select on Darwin. Sending an ACK
        # above recv may consume that error. Never block the virtio reader
        # waiting for a UDP packet after that readiness notification.
        udp.setblocking(False)
        counts=[0,0]
        while True:
            ready=select.select([stream,udp],[],[],remaining())[0]
            if stream in ready:
                data=recv()
                if not data: break
                try:
                    udp.send(data)
                    counts[0]+=1
                except ConnectionRefusedError:
                    # Darwin can report ICMP for a trailing QUIC ACK after the
                    # local sender has already sent its final status and exited.
                    if peer.wait(timeout=1)!=0: raise
            if udp in ready:
                try:
                    packet=udp.recv(4096)
                except BlockingIOError:
                    continue
                except ConnectionRefusedError:
                    if peer.wait(timeout=1)!=0: raise
                    continue
                send(packet)
                counts[1]+=1
        assert min(counts)>0
        assert peer.wait(timeout=remaining())==0
        assert vm.wait(timeout=remaining())==0
        print(mode,counts)
