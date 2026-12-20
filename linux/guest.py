"""Run the Linux ARM64 test executables from cargo's JSON report on an isolated Apple VM."""
import gzip, json, sys, os, shutil, stat, subprocess as sp, tempfile
from pathlib import Path
root=Path(__file__).resolve().parents[1]
os.chdir(root)
stage=root/"target/linux-deb"
tree=stage/"sysroot"
libs=tree/"usr/lib/aarch64-linux-gnu"
reports=root/"runs/mac"
strip=shutil.which("llvm-strip") or "/opt/homebrew/opt/llvm@22/bin/llvm-strip"
kernel,=(tree/"boot").glob("vmlinuz-*")
init="""#!/bin/sh
export HOME=/tmp PATH=/bin
/bin/busybox --install -s /bin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
ip link set lo up
uname -a
check() {
  set -e
  stream route 127.0.0.1:4343
  stream route '[::1]:4343'
  if stream host portal 127.0.0.1:0; then exit 1; fi
  for t in /tests/*; do echo "$t"; "$t" --test-threads=2; done
  echo STREAM_GUEST_OK
}
(check)
poweroff -f
"""
mode=sys.argv[1] if len(sys.argv)>1 else "tests"
assert mode in ("tests","media","linux-host","mac-host")
if mode!="tests":
    i=init.index("  stream route")
    j=init.index("  echo STREAM_GUEST_OK")
    if mode=="media":
        checks="  STREAM_SECONDS=5 STREAM_RTP=1 stream check\n  STREAM_SECONDS=5 STREAM_RELIABLE=1 stream check\n"
    else:
        checks="  guest-link\n"
    init=init[:i]+checks+init[j:]
with tempfile.TemporaryDirectory(dir=stage) as tmp:
    tmp=Path(tmp)
    with gzip.open(stage/"initrd.gz","wb",compresslevel=1) as f:
        def item(name,mode,data=b"",major=0,minor=0):
            path=name.encode()+b"\0"
            header=b"070701"+b"".join(f"{n:08x}".encode() for n in (1,mode,0,0,1,0,len(data),0,0,major,minor,len(path),0))
            f.write(header+path+b"\0"*(-(len(header)+len(path))%4))
            f.write(data+b"\0"*(-len(data)%4))
        def binary(name,path):
            dest=tmp/Path(name).name
            sp.run([strip,"-o",dest,path],check=True)
            item(name,stat.S_IFREG|0o755,dest.read_bytes())
        for name in ["bin","lib","tests","dev","sys","proc","tmp","etc","run"]:
            item(name,stat.S_IFDIR|0o755)
        item("dev/console",stat.S_IFCHR|0o600,major=5,minor=1)
        item("bin/busybox",stat.S_IFREG|0o755,(tree/"usr/bin/busybox").read_bytes())
        item("bin/sh",stat.S_IFLNK|0o777,b"busybox")
        for name in ["libasound.so.2","libm.so.6","libc.so.6","libgcc_s.so.1","ld-linux-aarch64.so.1"]:
            item("lib/"+name,stat.S_IFREG|0o755,(libs/name).read_bytes())
        binary("bin/stream",root/"target/aarch64-unknown-linux-gnu/release/stream")
        if mode!="tests":
            binary("bin/ffmpeg",stage/"ffmpeg-9.0.2/ffmpeg")
            binary("bin/guest-link",stage/"guest-link")
        tests=set()
        for line in (reports/"linux-test-binaries.jsonl").read_text().splitlines():
            result=json.loads(line)
            if result.get("executable") and result["profile"]["test"]:
                name=result["target"]["name"]
                tests.add(name)
                binary("tests/"+name,result["executable"])
        assert {"engine","stream_access","stream_mobile","stream"}<=tests
        item("init",stat.S_IFREG|0o755,init.encode())
        item("TRAILER!!!",0)
log=reports/("linux-guest.log" if mode=="tests" else f"linux-{mode}.log")
with log.open("w") as f:
    cmd=[stage/"boot",kernel,stage/"initrd.gz"]
    if mode.endswith("-host"):
        import interop
        interop.run(cmd,Path.home()/"Applications/Stream.app/Contents/MacOS/stream",f,mode)
    else:
        sp.run(cmd,stdout=f,stderr=sp.STDOUT,timeout=200,check=True)
result=log.read_text(errors="replace")
assert "STREAM_GUEST_OK" in result
if mode=="tests": assert result.count("test result: ok.")>=len(tests)
if mode.endswith("-host"): assert "STREAM_LINK_OK" in result
if mode!="tests":
    stats=[json.loads(line) for line in result.splitlines() if line.startswith('{"delivered"')]
    assert len(stats)==(2 if mode=="media" else 1)
    assert all(item["delivered"]>0 and item["lost"]==0 for item in stats)
    print(mode,stats)
print("Linux ARM64 tests passed")
