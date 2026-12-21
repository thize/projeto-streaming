"""ARM64 PipeWire + GStreamer + XDG ScreenCast Portal test in a disposable Apple VM.

Uses a real session dbus-daemon, real PipeWire daemon, real GStreamer videotestsrc
-> pipewiresink producer, and linux/mock-portal.c implementing the ScreenCast
portal D-Bus API (including Unix fd passing for OpenPipeWireRemote and Session.Closed
on SIGUSR1). Verifies:
  1. Positive capture via `stream host portal` + `stream verify` (zero loss)
  2. Live portal revocation (SIGUSR1 -> Session.Closed) stops streaming immediately
  3. Portal refusal (MOCK_PORTAL_REFUSE=1) fails with no X11 fallback
"""
import concurrent.futures
import gzip
import hashlib
import json
import os
from pathlib import Path
import stat
import subprocess as sp

os.chdir(Path(__file__).resolve().parents[1])
deb = Path("target/linux-deb")
base = Path("target/linux-pw")
root = base / "guest"
debs_dir = base / "debs"
root.mkdir(parents=True, exist_ok=True)
debs_dir.mkdir(parents=True, exist_ok=True)

ff = deb / "ffmpeg-9.0.2"
deps = json.loads(Path("linux/pipewire-deps.json").read_text())

for required in (deb / "boot", deb / "cc", ff / "ffmpeg", Path("target/aarch64-unknown-linux-gnu/release/stream")):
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

# Compile mock-portal against Debian ARM64 libdbus-1
dbus_inc = root / "usr/include/dbus-1.0"
dbus_arch_inc = root / "usr/lib/aarch64-linux-gnu/dbus-1.0/include"
pw_libs = root / "usr/lib/aarch64-linux-gnu"
sp.run(
    [
        str(deb / "cc"),
        "-std=c17",
        "-O2",
        "-Wall",
        "-Wextra",
        "-I" + str(dbus_inc),
        "-I" + str(dbus_arch_inc),
        "linux/mock-portal.c",
        "-L" + str(pw_libs),
        "-L" + str(deb / "sysroot/usr/lib/aarch64-linux-gnu"),
        "-ldbus-1",
        "-o",
        str(base / "mock-portal"),
    ],
    check=True,
)

init = r"""#!/bin/sh
export HOME=/tmp PATH=/bin:/usr/bin LD_LIBRARY_PATH=/lib:/usr/lib/aarch64-linux-gnu
export XDG_RUNTIME_DIR=/run
export PIPEWIRE_MODULE_DIR=/usr/lib/aarch64-linux-gnu/pipewire-0.3
export SPA_PLUGIN_DIR=/usr/lib/aarch64-linux-gnu/spa-0.2
export GST_PLUGIN_PATH=/usr/lib/aarch64-linux-gnu/gstreamer-1.0
export GST_REGISTRY=/tmp/gst-registry.bin
/bin/busybox --install -s /bin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
ip link set lo up
mkdir -p /dev/shm /run /tmp /etc/pipewire
mount -t tmpfs tmpfs /dev/shm
chmod 1777 /tmp
chmod 0700 /run

run_tests() {
  set -e
  dump_logs() {
    rc=$?
    if [ "$rc" -ne 0 ]; then
      echo "=== PW_FAILURE_LOGS rc=$rc ==="
      for f in /tmp/dbus.log /tmp/pw.log /tmp/src.log /tmp/portal1.log /tmp/h1.out /tmp/h1.err /tmp/v1.out /tmp/v1.err /tmp/h2.out /tmp/h2.err /tmp/v2.out /tmp/v2.err /tmp/h3.out /tmp/h3.err /tmp/portal3.log; do
        if [ -f "$f" ]; then echo "--- $f ---"; cat "$f"; fi
      done
    fi
  }
  trap dump_logs EXIT

  dbus-daemon --session --address=unix:path=/run/bus --nofork --nopidfile >/tmp/dbus.log 2>&1 &
  dbus_pid=$!
  export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/bus
  i=0
  while [ ! -S /run/bus ] && [ "$i" -lt 40 ]; do sleep 0.1; i=$((i+1)); done
  test -S /run/bus || { echo "DBUS_FAIL"; return 1; }

  pipewire >/tmp/pw.log 2>&1 &
  pw_pid=$!
  i=0
  while [ ! -S /run/pipewire-0 ] && [ "$i" -lt 50 ]; do sleep 0.1; i=$((i+1)); done
  test -S /run/pipewire-0 || { echo "PW_FAIL"; return 1; }

  start_producer() {
    gst-launch-1.0 -e -q videotestsrc is-live=true ! video/x-raw,format=I420,width=320,height=180,framerate=15/1 ! pipewiresink mode=provide stream-properties="p,media.class=Video/Source" >/tmp/src.log 2>&1 &
    src_pid=$!
    sleep 1.5
    node_id="$(pw-cli ls Node 2>/dev/null | awk '
      /^\tid / { id=$2; gsub(/,/, "", id) }
      /node.name = "gst-launch/ { print id; exit }
      /media.class = "Video\/Source"/ { print id; exit }
    ')"
    if [ -z "$node_id" ]; then
      echo "NODE_DUMP_START"
      pw-cli ls Node 2>&1 || true
      echo "NODE_DUMP_END"
      return 1
    fi
    echo "FOUND_PW_NODE=$node_id"
  }

  # Case 1: Positive PipeWire portal capture -> stream verify (stop via clean EOS)
  start_producer
  mock-portal "$node_id" >/tmp/portal1.log 2>&1 &
  portal_pid=$!
  sleep 0.5
  STREAM_RELIABLE=1 STREAM_FPS=15 stream host portal 127.0.0.1:4343 >/tmp/h1.out 2>/tmp/h1.err &
  h1=$!
  i=0
  while [ "$(wc -l </tmp/h1.out 2>/dev/null || echo 0)" -lt 2 ] && [ "$i" -lt 80 ]; do sleep 0.1; i=$((i+1)); done
  if [ "$(wc -l </tmp/h1.out 2>/dev/null || echo 0)" -lt 2 ]; then
    echo "H1_START_FAIL"
    return 1
  fi
  sed -n '2p' /tmp/h1.out | STREAM_RELIABLE=1 stream verify 127.0.0.1:4343 >/tmp/v1.out 2>/tmp/v1.err &
  v1=$!
  sleep 4.5
  kill -INT "$src_pid" 2>/dev/null || true
  wait "$src_pid" 2>/dev/null || true
  wait "$v1"
  wait "$h1"
  cat /tmp/v1.out
  echo "PORTAL_CAPTURE_OK"
  kill "$portal_pid" 2>/dev/null || true
  wait "$portal_pid" 2>/dev/null || true

  # Case 2: Live portal revocation (SIGUSR1 -> Session.Closed)
  start_producer
  mock-portal "$node_id" >/tmp/portal1.log 2>&1 &
  portal_pid=$!
  sleep 0.5
  STREAM_RELIABLE=1 STREAM_FPS=15 stream host portal 127.0.0.1:4343 >/tmp/h2.out 2>/tmp/h2.err &
  h2=$!
  i=0
  while [ "$(wc -l </tmp/h2.out 2>/dev/null || echo 0)" -lt 2 ] && [ "$i" -lt 80 ]; do sleep 0.1; i=$((i+1)); done
  if [ "$(wc -l </tmp/h2.out 2>/dev/null || echo 0)" -lt 2 ]; then
    echo "H2_START_FAIL"
    return 1
  fi
  sed -n '2p' /tmp/h2.out | STREAM_RELIABLE=1 stream verify 127.0.0.1:4343 >/tmp/v2.out 2>/tmp/v2.err &
  v2=$!
  sleep 1.5
  kill -USR1 "$portal_pid"
  set +e
  wait "$h2"
  h2_rc=$?
  wait "$v2"
  set -e
  echo "H2_RC=$h2_rc"
  cat /tmp/h2.err
  if [ "$h2_rc" -ne 0 ] && grep -q "Compartilhamento encerrado pelo portal" /tmp/h2.err; then
    echo "PORTAL_REVOKE_OK"
  else
    echo "PORTAL_REVOKE_FAIL"
    return 1
  fi
  kill "$src_pid" "$portal_pid" 2>/dev/null || true
  wait "$src_pid" 2>/dev/null || true
  wait "$portal_pid" 2>/dev/null || true

  # Case 3: Portal refusal (no X11 fallback)
  MOCK_PORTAL_REFUSE=1 mock-portal "$node_id" >/tmp/portal3.log 2>&1 &
  portal3=$!
  sleep 0.5
  set +e
  DISPLAY=:99 STREAM_RELIABLE=1 stream host portal 127.0.0.1:4343 >/tmp/h3.out 2>/tmp/h3.err
  h3_rc=$?
  set -e
  kill "$portal3" 2>/dev/null || true
  wait "$portal3" 2>/dev/null || true
  if [ "$h3_rc" -ne 0 ]; then
    echo "PORTAL_REFUSE_OK"
  else
    echo "PORTAL_REFUSE_FAIL"
    return 1
  fi

  kill "$pw_pid" "$dbus_pid" 2>/dev/null || true
  echo "STREAM_PIPEWIRE_PORTAL_ALL_OK"
}
(run_tests)
echo "PW_TEST_RC=$?"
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

    def put_tree(src, dst_prefix):
        if not src.exists():
            return
        for p in [src, *sorted(src.rglob("*"))]:
            rel = p.relative_to(src)
            name = dst_prefix if str(rel) == "." else f"{dst_prefix}/{rel}"
            if name in seen:
                continue
            seen.add(name)
            if p.is_symlink():
                item(name, stat.S_IFLNK | 0o777, os.readlink(p).encode())
            elif p.is_dir():
                item(name, stat.S_IFDIR | 0o755)
            else:
                mode = 0o755 if (p.stat().st_mode & 0o111) else 0o644
                item(name, stat.S_IFREG | mode, p.read_bytes())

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
        "bin", "usr", "usr/bin", "usr/lib", "usr/lib/aarch64-linux-gnu",
        "usr/libexec", "usr/share", "lib", "dev", "sys", "proc", "tmp", "etc", "run",
    ]:
        put_dir(n)
    item("dev/console", stat.S_IFCHR | 0o600, major=5, minor=1)
    put("bin/busybox", deb / "sysroot/usr/bin/busybox")
    item("bin/sh", stat.S_IFLNK | 0o777, b"busybox")
    for name in ("dbus-daemon", "pipewire", "pw-cli", "pw-dump", "gst-launch-1.0"):
        p = root / "usr/bin" / name
        if p.exists():
            put("bin/" + name, p)
    gst_scanner = root / "usr/lib/aarch64-linux-gnu/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner"
    if gst_scanner.exists():
        put_dir("usr/lib/aarch64-linux-gnu/gstreamer1.0")
        put_dir("usr/lib/aarch64-linux-gnu/gstreamer1.0/gstreamer-1.0")
        put("usr/lib/aarch64-linux-gnu/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner", gst_scanner)
    for p in sorted(pw_libs.glob("*.so*")):
        put("lib/" + p.name, p)
    for name in ("libasound.so.2", "libm.so.6", "libc.so.6", "libgcc_s.so.1", "ld-linux-aarch64.so.1"):
        put("lib/" + name, deb / "sysroot/usr/lib/aarch64-linux-gnu" / name)
    for sub in ("pipewire-0.3", "spa-0.2", "gstreamer-1.0"):
        put_tree(pw_libs / sub, f"usr/lib/aarch64-linux-gnu/{sub}")
    put_tree(root / "usr/share/pipewire", "usr/share/pipewire")
    put_tree(root / "usr/share/spa-0.2", "usr/share/spa-0.2")
    put_tree(root / "usr/share/dbus-1", "usr/share/dbus-1")
    put_tree(root / "etc/pipewire", "etc/pipewire")
    put("bin/ffmpeg", ff / "ffmpeg")
    put("bin/stream", Path("target/aarch64-unknown-linux-gnu/release/stream"))
    put("bin/mock-portal", base / "mock-portal")
    item("etc/passwd", stat.S_IFREG | 0o644, b"root:x:0:0:root:/tmp:/bin/sh\n")
    item("etc/group", stat.S_IFREG | 0o644, b"root:x:0:\n")
    item("etc/nsswitch.conf", stat.S_IFREG | 0o644, b"passwd: files\ngroup: files\n")
    item("init", stat.S_IFREG | 0o755, init.encode())
    item("TRAILER!!!", 0)

kernel, = (deb / "sysroot/boot").glob("vmlinuz-*")
log = base / "vm.log"
with log.open("w") as f:
    sp.run([deb / "boot", kernel, initrd], stdout=f, stderr=sp.STDOUT, timeout=180, check=True)
output = log.read_text(errors="replace").replace("\r", "")
print(output[-2500:])
for marker in ("PORTAL_CAPTURE_OK", "PORTAL_REVOKE_OK", "PORTAL_REFUSE_OK", "STREAM_PIPEWIRE_PORTAL_ALL_OK"):
    if marker not in output:
        raise RuntimeError(f"missing marker: {marker}")
stats = [json.loads(line) for line in output.splitlines() if line.startswith('{"delivered"')]
if not stats or stats[0]["delivered"] <= 0 or stats[0]["lost"] != 0:
    raise RuntimeError(f"invalid portal capture stats: {stats}")
print("PipeWire + Portal ARM64 VM test passed", stats[0])
