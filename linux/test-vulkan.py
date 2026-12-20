"""ARM64 Vulkan smoke test. Run after linux/test-on-mac.sh. Nothing installed in macOS."""
import concurrent.futures, gzip, hashlib, json, os, re, stat, subprocess as sp
from pathlib import Path

os.chdir(Path(__file__).resolve().parents[1])
base = Path("target/linux-vk")
deb = Path("target/linux-deb")
root = base/"guest"
libs = root/"usr/lib/aarch64-linux-gnu"
root.mkdir(parents=True, exist_ok=True)
ff = deb/"ffmpeg-9.0.2"
deps = json.loads(Path("linux/vulkan-deps.json").read_text())

def fetch(name):
    dest = base/Path(name).name
    if not dest.exists():
        sp.run(["curl","-fsSL","--retry","2","--max-time","120","https://deb.debian.org/debian/"+name,"-o",dest],check=True)
    if hashlib.sha256(dest.read_bytes()).hexdigest() != deps[name]:
        raise RuntimeError("Digest mismatch: "+name)
    return dest

with concurrent.futures.ThreadPoolExecutor(5) as pool:
    for archive in pool.map(fetch,deps):
        member = next(x for x in sp.check_output(["bsdtar","-tf",archive],text=True).splitlines() if x.startswith("data.tar"))
        with sp.Popen(["bsdtar","-xOf",archive,member],stdout=sp.PIPE) as unpack:
            sp.run(["bsdtar","-xf","-","-C",root],stdin=unpack.stdout,check=True)
            if unpack.wait(): raise RuntimeError(archive)

sp.run([deb/"cc","-std=c17","-Wall","-Wextra","-O2","-DSTREAM_TEST_READBACK",
        "-I"+str(root/"usr/include"),"-I"+str(ff),"linux/vulkan-player.c",
        *[ff/name/(name+".a") for name in ["libavformat","libavcodec","libswscale","libswresample","libavutil"]],
        "-L"+str(deb/"sysroot/usr/lib/aarch64-linux-gnu"),"-lopus","-lx264","-L"+str(libs),
        "-lSDL3","-lm","-ldl","-lpthread","-o",base/"player"],check=True)
sp.run(["ffmpeg","-loglevel","error","-f","lavfi","-i","testsrc2=size=320x180:rate=10",
        "-f","lavfi","-i","sine=frequency=440","-t","1","-c:v","libx264","-preset","ultrafast",
        "-c:a","libopus","-f","mpegts","-y",base/"sample.ts"],check=True)
init="""#!/bin/sh
export HOME=/tmp PATH=/bin:/usr/bin LD_LIBRARY_PATH=/lib:/lib/pulseaudio
/bin/busybox --install -s /bin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
ip link set lo up
mkdir -p /dev/shm /var/lib/xkb
mount -t tmpfs tmpfs /dev/shm
chmod 1777 /tmp
export XDG_RUNTIME_DIR=/run DISPLAY=:99 SDL_VIDEO_DRIVER=x11 SDL_AUDIO_DRIVER=dummy
export VK_DRIVER_FILES=/lvp.json LP_NUM_THREADS=2
Xvfb :99 -nolisten tcp -screen 0 1024x768x24 -extension GLX &
sleep 1
/bin/player -f mpegts -i pipe:0 </sample.ts && echo VK_SUCCESS
SDL_VIDEO_DRIVER=dummy STREAM_SYSTEM_FFPLAY=/bin/fallback /bin/player -f mpegts -i pipe:0 </sample.ts && echo FALLBACK_OK
export STREAM_LINUX_PLAYER=vulkan STREAM_SECONDS=2 STREAM_FPS=15
/AppRun host demo 127.0.0.1:4343 >/tmp/invite &
host=$!
sleep 1
sed -n '2p' /tmp/invite | /AppRun play 127.0.0.1:4343 && wait "$host" && echo STREAM_OK
poweroff -f
"""
with gzip.open(base/'test.gz','wb',compresslevel=1) as f:
 def item(name,mode,data=b'',major=0,minor=0):
    path=name.encode()+b'\0'
    header=b'070701'+b''.join(f'{n:08x}'.encode() for n in (1,mode,0,0,1,0,len(data),0,0,major,minor,len(path),0))
    f.write(header+path+b'\0'*(-(len(header)+len(path))%4))
    f.write(data+b'\0'*(-len(data)%4))
 def put(name,p):
    if p.is_symlink():item(name,stat.S_IFLNK|0o777,os.readlink(p).encode())
    elif p.is_dir():item(name,stat.S_IFDIR|0o755)
    else:item(name,stat.S_IFREG|0o755,p.read_bytes())
 for n in 'bin usr usr/bin usr/libexec usr/libexec/stream-vulkan usr/share usr/share/X11 lib dev sys proc tmp etc run'.split():item(n,stat.S_IFDIR|0o755)
 item('dev/console',stat.S_IFCHR|0o600,major=5,minor=1)
 put('bin/busybox',deb/'sysroot/usr/bin/busybox')
 item('bin/sh',stat.S_IFLNK|0o777,b'busybox')
 for n in ['Xvfb','xkbcomp']:put('usr/bin/'+n,root/'usr/bin'/n)
 for p in sorted(libs.glob('*.so*')):
    if p.name.startswith('libvulkan_') and 'lvp' not in p.name: continue
    if 'gallium' not in p.name:put('lib/'+p.name,p)
 for p in (libs/"pulseaudio").glob("*.so*"):put("lib/"+p.name,p)
 xkb=root/'usr/share/X11/xkb'
 for p in [xkb,*sorted(xkb.rglob('*'))]:put(str(p.relative_to(root)),p)
 put('lvp.json',root/'usr/share/vulkan/icd.d/lvp_icd.json')
 put('sample.ts',base/'sample.ts')
 put('usr/libexec/stream-vulkan/ffplay',base/'player')
 item('bin/player',stat.S_IFLNK|0o777,b'/usr/libexec/stream-vulkan/ffplay')
 item('bin/fallback',stat.S_IFREG|0o755,b'#!/bin/sh\ncmp - /sample.ts\n')
 put('AppRun',Path('linux/AppRun'))
 put('usr/bin/stream',Path('target/aarch64-unknown-linux-gnu/release/stream'))
 put('bin/ffmpeg',ff/'ffmpeg')
 item('init',stat.S_IFREG|0o755,init.encode())
 item('TRAILER!!!',0)
with (base/'vm.log').open('w') as f:sp.run([deb/'boot',next((deb/'sysroot/boot').glob('vmlinuz-*')),base/'test.gz'],stdout=f,stderr=sp.STDOUT,timeout=90,check=True)
output=(base/'vm.log').read_text(errors='replace')
print(output[-1000:])
for marker in ['VK_SUCCESS','FALLBACK_OK','STREAM_OK','renderer=vulkan display=x11 upload=cpu']:
    if marker not in output: raise RuntimeError("missing "+marker)
if output.count('Vulkan readback OK') < 2 or not re.search(r'frames=10 audio_samples=[1-9]',output):
    raise RuntimeError("incomplete video or audio")
