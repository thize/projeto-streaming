"""Build and run an experimental ARM64 CLI AppImage inside the disposable Debian VM.

Run bash linux/test-on-mac.sh first on Apple Silicon to prepare local inputs.
Then run python3 linux/test-appimage-cli.py --download once to populate
runs/linux/appimage-cache/. Omit --download for subsequent offline runs.
The AppImage requires system FFmpeg and ALSA. It has no graphical launcher.
"""
import argparse
import base64
import gzip
import hashlib
import json
from pathlib import Path
import stat
import subprocess as sp
import tempfile

repo = Path(__file__).resolve().parents[1]
stage = repo / "target/linux-deb"
reports = repo / "runs/linux"
cache = reports / "appimage-cache"
cli = repo / "target/aarch64-unknown-linux-gnu/release/stream"
ffmpeg = stage / "ffmpeg-9.0.2/ffmpeg"
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--download", action="store_true", help=f"Fetch missing files into {cache}")
args = parser.parse_args()
cache.mkdir(parents=True, exist_ok=True)

def digest(data):
    return hashlib.sha256(data).hexdigest()

def checked(path, expected):
    if digest(path.read_bytes()) != expected:
        raise RuntimeError(f"Unexpected SHA-256 for {path}")
    return path

def fetch(url, expected):
    target = cache / url.rsplit("/", 1)[1]
    if not target.exists():
        if not args.download:
            raise SystemExit(f"Missing {target}. Use --download to fill {cache}.")
        print(f"Downloading {url} to {target}", flush=True)
        with tempfile.TemporaryDirectory(dir=cache) as tmp:
            dest = Path(tmp) / "download"
            sp.run(["curl", "--proto", "=https", "-fsSL", "--max-time", "180",
                    "--retry", "2", url, "-o", dest], check=True)
            checked(dest, expected).replace(target)
    return checked(target, expected)

def extract(path, dest):
    entries = sp.check_output(["bsdtar", "-tf", path], text=True).splitlines()
    archive, = [name for name in entries if name.startswith("data.tar")]
    with sp.Popen(["bsdtar", "-xOf", path, archive], stdout=sp.PIPE) as process:
        sp.run(["bsdtar", "-xf", "-", "-C", dest], stdin=process.stdout, check=True)
        if process.wait():
            raise RuntimeError(f"Failed to extract {path}")

for required in (cli, ffmpeg, stage / "boot"):
    if not required.is_file():
        raise SystemExit(f"Missing {required}. Run bash linux/test-on-mac.sh first.")
stream = cli.read_bytes()
if (repo / "web/built/app.js").read_bytes() not in stream:
    raise SystemExit("The Linux CLI embeds an older web build. Rebuild it first.")

# Continuous releases can change. Refuse any newer binary until reviewed.
runtime = fetch("https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-aarch64",
                "9a72a744d221576c9347ec074243acc5c3c7568896b12714e0e82e9f0bf47900")
tool = fetch("https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-aarch64.AppImage",
             "d6a061996de690434996c2a523eafedd0a23780aaf02d69ce364537e71607e94")
extras = {
    "pool/main/b/bzip2/libbz2-1.0_1.0.8-6_arm64.deb": "3537fe4fc577a60c8a9568873cd577db7ebc135eb8bb1825f18caf8972d9d2f2",
    "pool/main/f/file/file_5.46-5_arm64.deb": "6160ce90e6246a12eb644685dde480d6d7383bb733fa3b3e16b171348d05ba26",
    "pool/main/f/file/libmagic-mgc_5.46-5_arm64.deb": "3b09b5391373b137ea8c881fafdf708d621816c27cd546edaaf559204490ab5d",
    "pool/main/f/file/libmagic1t64_5.46-5_arm64.deb": "c37244e188d63139b0e7d175a1d8e81253a6b505dac7b5c14e2fd9142f1f5672",
    "pool/main/libz/libzstd/libzstd1_1.5.7+dfsg-1_arm64.deb": "924540bd59fdbfa77a0604360efdaca54411a43daf11c7e002a3c64791b67448",
    "pool/main/x/xz-utils/liblzma5_5.8.1-1+deb13u2_arm64.deb": "88f3aa499dc30edf01b9209ab40f11e37edfbecef971f84f4721de1874ed4827",
    "pool/main/z/zlib/zlib1g_1.3.dfsg+really1.3.1-1+deb13u1_arm64.deb": "0e41b3d7ad8ad7fcd36dd4d61ca91a70018478fc4af652e044f4be770784ddff"
}
init="""#!/bin/sh
export MAGIC=/magic.mgc HOME=/tmp PATH=/bin TMPDIR=/tmp ARCH=aarch64
/bin/busybox --install -s /bin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
ip link set lo up
uname -a
test_app() {
  set -e
  cd /tmp
  echo "Guest preflight"
  for name in cargo ffmpeg ffplay secret-tool appimagetool; do command -v "$name" || echo "Missing $name"; done
  test ! -f /Stream.AppDir/usr/bin/launcher && echo "Missing GPUI Linux launcher"
  appimagetool --appimage-extract-and-run --runtime-file /runtime-aarch64 /Stream.AppDir /tmp/Stream-CLI-aarch64.AppImage
  image=/tmp/Stream-CLI-aarch64.AppImage
  sha256sum "$image"
  "$image" --appimage-extract-and-run route 127.0.0.1:4343
  STREAM_SECONDS=3 "$image" --appimage-extract-and-run check
  echo F03_BEGIN
  base64 "$image"
  echo F03_END
  echo STREAM_F03_CLI_OK
}
(test_app)
poweroff -f
"""

with tempfile.TemporaryDirectory(dir=reports) as folder:
    work = Path(folder)
    packages = json.loads((repo / "linux/guest-deps.json").read_text())
    for rel, sha in packages.items():
        path = stage / Path(rel).name
        if path.name.startswith(("libasound2t64_", "libc6_", "libgcc-s1_", "busybox-static_", "linux-image-")):
            extract(checked(path, sha), work)
    for rel, sha in extras.items():
        extract(fetch("https://deb.debian.org/debian/" + rel, sha), work)
    kernel, = (work / "boot").glob("vmlinuz-*")
    initrd = work / "initrd.gz"
    libs = work / "usr/lib/aarch64-linux-gnu"
    with gzip.open(initrd, "wb", compresslevel=1) as f:
        def item(name,mode,data=b"",major=0,minor=0):
            path=name.encode()+b"\0"
            header=b"070701"+b"".join(f"{n:08x}".encode() for n in (1,mode,0,0,1,0,len(data),0,0,major,minor,len(path),0))
            f.write(header+path+b"\0"*(-(len(header)+len(path))%4))
            f.write(data+b"\0"*(-len(data)%4))
        def binary(name,path):
            item(name,stat.S_IFREG|0o755,Path(path).read_bytes())
        for name in ["bin","lib","dev","sys","proc","tmp","etc","run","usr","Stream.AppDir","Stream.AppDir/usr","Stream.AppDir/usr/bin"]:
            item(name,stat.S_IFDIR|0o755)
        item("dev/console",stat.S_IFCHR|0o600,major=5,minor=1)
        binary("bin/busybox",work/"usr/bin/busybox")
        item("bin/sh",stat.S_IFLNK|0o777,b"busybox")
        for name in ("libasound.so.2", "libm.so.6", "libc.so.6", "libgcc_s.so.1", "ld-linux-aarch64.so.1",
                     "libmagic.so.1", "libbz2.so.1.0", "liblzma.so.5", "libz.so.1", "libzstd.so.1"):
            binary("lib/" + name, libs / name)
        binary("runtime-aarch64", runtime)
        binary("bin/appimagetool", tool)
        binary("bin/file", work / "usr/bin/file")
        binary("magic.mgc", work / "usr/lib/file/magic.mgc")
        binary("bin/ffmpeg", ffmpeg)
        item("Stream.AppDir/usr/bin/stream", stat.S_IFREG | 0o755, stream)
        binary('Stream.AppDir/stream.svg',repo/'linux/stream.svg')
        entry=(repo/'linux/AppRun').read_text().replace('exec "$dir/launcher"', 'echo "Stream CLI: run with check or route ADDRESS"; exit 0')
        desktop=(repo/'linux/stream.desktop').read_text().replace('Name=Stream','Name=Stream CLI').replace('Terminal=false','Terminal=true')
        item('Stream.AppDir/AppRun',stat.S_IFREG|0o755,entry.encode())
        item('Stream.AppDir/stream.desktop',stat.S_IFREG|0o644,desktop.encode())
        item("init",stat.S_IFREG|0o755,init.encode())
        item("TRAILER!!!",0)

    output = sp.run([stage / "boot", kernel, initrd], stdout=sp.PIPE, stderr=sp.STDOUT,
                    timeout=190, check=True).stdout
    prefix, _, rest = output.partition(b"F03_BEGIN")
    data, _, suffix = rest.partition(b"F03_END")
    result = (prefix + suffix).decode(errors="replace").replace("\r", "")
    report = reports / "f03.log"
    report.write_text(f"CLI SHA-256 {digest(stream)}\nFFmpeg SHA-256 {digest(ffmpeg.read_bytes())}\n" + result)
    if "STREAM_F03_CLI_OK" not in result:
        raise RuntimeError(f"Guest failed. See {report}")
    image = base64.b64decode(b"".join(data.split()), validate=True)
    name = "Stream-CLI-aarch64.AppImage"
    if f"{digest(image)}  /tmp/{name}" not in result.splitlines():
        raise RuntimeError("Image checksum mismatch")
    stats, = [json.loads(line) for line in result.splitlines() if line.startswith('{"delivered"')]
    if not stats["delivered"] or stats["lost"]:
        raise RuntimeError(f"Unexpected media statistics {stats}")
    tmp = work / name
    tmp.write_bytes(image)
    tmp.chmod(0o755)
    tmp.replace(reports / name)
    (reports / "appimage.sha256").write_text(
        f"{digest(stream)}  target/aarch64-unknown-linux-gnu/release/stream\n"
        f"{digest(image)}  runs/linux/{name}\n")
    print(reports / name, digest(image), stats)
