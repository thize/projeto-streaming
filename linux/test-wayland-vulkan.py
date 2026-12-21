"""ARM64 Wayland + Vulkan + AppImage smoke test inside a disposable Apple VM.

Requires `bash linux/test-on-mac.sh` and `python3 linux/test-appimage-cli.py`
(for runs/linux/appimage-cache) plus `python3 linux/test-vulkan.py` (for
target/linux-vk/guest and player). Downloads & SHA-256-verifies only the extra
Debian 13 ARM64 packages listed in linux/wayland-deps.json. Nothing is installed
into macOS.
"""
import concurrent.futures
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess as sp

os.chdir(Path(__file__).resolve().parents[1])
deb = Path("target/linux-deb")
vk = Path("target/linux-vk")
base = Path("target/linux-wl")
root = base / "guest"
debs_dir = base / "debs"
root.mkdir(parents=True, exist_ok=True)
debs_dir.mkdir(parents=True, exist_ok=True)

ff = deb / "ffmpeg-9.0.2"
cache = Path("runs/linux/appimage-cache")
deps = json.loads(Path("linux/wayland-deps.json").read_text())

for required in (deb / "boot", deb / "ffmpeg-9.0.2/ffmpeg", vk / "player", vk / "sample.ts",
                 vk / "guest/usr/share/vulkan/icd.d/lvp_icd.json",
                 cache / "runtime-aarch64", cache / "appimagetool-aarch64.AppImage"):
    if not required.exists():
        raise SystemExit(f"Missing prerequisite {required}")


def fetch(item):
    rel, expected = item
    dest = debs_dir / Path(rel).name
    if not dest.exists():
        sp.run(
            ["curl", "-fsSL", "--retry", "2", "--max-time", "120", "https://deb.debian.org/debian/" + rel, "-o", dest],
            check=True,
        )
    if hashlib.sha256(dest.read_bytes()).hexdigest() != expected:
        raise RuntimeError(f"SHA-256 mismatch for {rel}")
    return dest


with concurrent.futures.ThreadPoolExecutor(6) as pool:
    for archive in pool.map(fetch, deps.items()):
        member = next(x for x in sp.check_output(["bsdtar", "-tf", archive], text=True).splitlines() if x.startswith("data.tar"))
        with sp.Popen(["bsdtar", "-xOf", archive, member], stdout=sp.PIPE) as unpack:
            sp.run(["bsdtar", "-xf", "-", "-C", root], stdin=unpack.stdout, check=True)
            if unpack.wait():
                raise RuntimeError(f"Extract failed: {archive}")

# Overlay vulkan guest packages (mesa/lavapipe/xkb) first, then wayland guest packages.
vk_libs = vk / "guest/usr/lib/aarch64-linux-gnu"
wl_libs = root / "usr/lib/aarch64-linux-gnu"

init = """#!/bin/sh
export HOME=/tmp PATH=/bin:/usr/bin LD_LIBRARY_PATH=/lib:/lib/libdecor-plugins:/lib/pulseaudio
export MAGIC=/magic.mgc TMPDIR=/tmp ARCH=aarch64
/bin/busybox --install -s /bin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
ip link set lo up
mkdir -p /dev/shm /var/lib/xkb /run
mount -t tmpfs tmpfs /dev/shm
chmod 1777 /tmp
chmod 0700 /run
export XDG_RUNTIME_DIR=/run
export WLR_BACKENDS=headless
export WLR_RENDERER=pixman
export WLR_HEADLESS_OUTPUTS=1
export LIBSEAT_BACKEND=noop
export XDG_SESSION_TYPE=wayland
export VK_DRIVER_FILES=/lvp.json LP_NUM_THREADS=2
export SDL_VIDEO_DRIVER=wayland SDL_AUDIO_DRIVER=dummy
export SDL_VIDEO_WAYLAND_ALLOW_LIBDECOR=0
export LIBDECOR_PLUGIN_DIR=/lib/libdecor-plugins
export MESA_VK_WSI_PRESENT_MODE=immediate
export SDL_LOGGING=verbose
export VK_LOADER_DEBUG=error,warn
unset WAYLAND_DISPLAY
echo "WL_BOOT_OK"

timeout -s KILL 75 cage -s -- /bin/sh -c '
  set -x
  echo "CAGE_CLIENT_STARTED display=$WAYLAND_DISPLAY"
  timeout -s KILL 25 /bin/player -f mpegts -i pipe:0 </sample.ts && echo WAYLAND_VK_OK
  export STREAM_LINUX_PLAYER=vulkan STREAM_SECONDS=2 STREAM_FPS=15
  /AppRun host demo 127.0.0.1:4343 >/tmp/invite 2>/tmp/host.err &
  host=$!
  sleep 1
  timeout -s KILL 25 sh -c "sed -n 2p /tmp/invite | /AppRun play 127.0.0.1:4343" && wait "$host" && echo WAYLAND_STREAM_OK
  appimagetool --appimage-extract-and-run --runtime-file /runtime-aarch64 /Vulkan.AppDir /tmp/Stream-Vulkan-aarch64.AppImage >/tmp/appimg.log 2>&1 || { cat /tmp/appimg.log; exit 1; }
  /tmp/Stream-Vulkan-aarch64.AppImage --appimage-extract-and-run host demo 127.0.0.1:4343 >/tmp/invite2 2>/tmp/host2.err &
  host2=$!
  sleep 1
  timeout -s KILL 25 sh -c "sed -n 2p /tmp/invite2 | /tmp/Stream-Vulkan-aarch64.AppImage --appimage-extract-and-run play 127.0.0.1:4343" && wait "$host2" && echo WAYLAND_APPIMAGE_OK
'
rc=$?
echo "CAGE_EXIT=$rc"
poweroff -f
"""

initrd = base / "test.gz"
with gzip.open(initrd, "wb", compresslevel=1) as f:
    def item(name, mode, data=b"", major=0, minor=0):
        path = name.encode() + b"\0"
        header = b"070701" + b"".join(f"{n:08x}".encode() for n in (1, mode, 0, 0, 1, 0, len(data), 0, 0, major, minor, len(path), 0))
        f.write(header + path + b"\0" * (-(len(header) + len(path)) % 4))
        f.write(data + b"\0" * (-len(data) % 4))

    seen = set()

    def put_dir(name):
        if name in seen:
            return
        seen.add(name)
        item(name, stat.S_IFDIR | 0o755)

    def put(name, p):
        if name in seen:
            return
        seen.add(name)
        if p.is_symlink():
            item(name, stat.S_IFLNK | 0o777, os.readlink(p).encode())
        elif p.is_dir():
            item(name, stat.S_IFDIR | 0o755)
        else:
            item(name, stat.S_IFREG | 0o755, p.read_bytes())

    for n in [
        "bin", "usr", "usr/bin", "usr/libexec", "usr/libexec/stream-vulkan",
        "usr/share", "usr/share/X11", "lib", "lib/libdecor-plugins", "dev",
        "sys", "proc", "tmp", "etc", "run",
        "Vulkan.AppDir", "Vulkan.AppDir/usr", "Vulkan.AppDir/usr/bin",
        "Vulkan.AppDir/usr/libexec", "Vulkan.AppDir/usr/libexec/stream-vulkan",
    ]:
        put_dir(n)
    item("dev/console", stat.S_IFCHR | 0o600, major=5, minor=1)
    put("bin/busybox", deb / "sysroot/usr/bin/busybox")
    item("bin/sh", stat.S_IFLNK | 0o777, b"busybox")
    put("bin/cage", root / "usr/bin/cage")
    put("bin/appimagetool", cache / "appimagetool-aarch64.AppImage")
    put("runtime-aarch64", cache / "runtime-aarch64")
    # file/magic for appimagetool
    for debname in ("file_5.46-5_arm64.deb", "libmagic1t64_5.46-5_arm64.deb", "libmagic-mgc_5.46-5_arm64.deb"):
        archive = cache / debname
        member = next(x for x in sp.check_output(["bsdtar", "-tf", archive], text=True).splitlines() if x.startswith("data.tar"))
        with sp.Popen(["bsdtar", "-xOf", archive, member], stdout=sp.PIPE) as unpack:
            sp.run(["bsdtar", "-xf", "-", "-C", root], stdin=unpack.stdout, check=True)
            if unpack.wait():
                raise RuntimeError(debname)
    put("bin/file", root / "usr/bin/file")
    put("magic.mgc", root / "usr/lib/file/magic.mgc")

    for dir_src in (vk_libs, wl_libs):
        if not dir_src.exists():
            continue
        for p in sorted(dir_src.glob("*.so*")):
            if p.name.startswith("libvulkan_") and "lvp" not in p.name:
                continue
            if "gallium" in p.name:
                continue
            put("lib/" + p.name, p)
    for sub in ("libdecor/plugins-1",):
        plugdir = wl_libs / sub
        if plugdir.exists():
            for p in sorted(plugdir.glob("*.so*")):
                put("lib/libdecor-plugins/" + p.name, p)
    if (vk_libs / "pulseaudio").exists():
        for p in (vk_libs / "pulseaudio").glob("*.so*"):
            put("lib/" + p.name, p)

    # Also copy libc/libgcc/libm/ld-linux from deb sysroot in case not already in vk/wl
    for name in ("libasound.so.2", "libm.so.6", "libc.so.6", "libgcc_s.so.1", "ld-linux-aarch64.so.1"):
        put("lib/" + name, deb / "sysroot/usr/lib/aarch64-linux-gnu" / name)

    xkb = vk / "guest/usr/share/X11/xkb"
    for p in [xkb, *sorted(xkb.rglob("*"))]:
        put(str(p.relative_to(vk / "guest")), p)
    put("lvp.json", vk / "guest/usr/share/vulkan/icd.d/lvp_icd.json")
    put("sample.ts", vk / "sample.ts")
    put("usr/libexec/stream-vulkan/ffplay", vk / "player")
    item("bin/player", stat.S_IFLNK | 0o777, b"/usr/libexec/stream-vulkan/ffplay")
    put("AppRun", Path("linux/AppRun"))
    put("usr/bin/stream", Path("target/aarch64-unknown-linux-gnu/release/stream"))
    put("bin/ffmpeg", ff / "ffmpeg")

    # Populate Vulkan.AppDir
    put("Vulkan.AppDir/AppRun", Path("linux/AppRun"))
    item("Vulkan.AppDir/stream.desktop", stat.S_IFREG | 0o644, Path("linux/stream.desktop").read_bytes())
    item("Vulkan.AppDir/stream.svg", stat.S_IFREG | 0o644, Path("linux/stream.svg").read_bytes())
    put("Vulkan.AppDir/usr/bin/stream", Path("target/aarch64-unknown-linux-gnu/release/stream"))
    put("Vulkan.AppDir/usr/libexec/stream-vulkan/ffplay", vk / "player")

    item("init", stat.S_IFREG | 0o755, init.encode())
    item("TRAILER!!!", 0)

kernel, = (deb / "sysroot/boot").glob("vmlinuz-*")
log = base / "vm.log"
with log.open("w") as f:
    sp.run([deb / "boot", kernel, initrd], stdout=f, stderr=sp.STDOUT, timeout=110, check=True)
output = log.read_text(errors="replace").replace("\r", "")
print(output[-2000:])
for marker in ("WAYLAND_VK_OK", "WAYLAND_STREAM_OK", "WAYLAND_APPIMAGE_OK", "renderer=vulkan display=wayland upload=cpu"):
    if marker not in output:
        raise RuntimeError(f"missing marker: {marker}")
if output.count("Vulkan readback OK") < 3 or not re.search(r"frames=10 audio_samples=[1-9]", output):
    raise RuntimeError("incomplete Wayland Vulkan video/audio readback")
print("Wayland + Vulkan + AppImage ARM64 VM test passed")
