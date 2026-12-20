"""List package metadata for local review. No signing keys, browser URLs or machine-specific paths."""
from pathlib import Path
import json, os, re, subprocess as sp, zipfile
root=Path(__file__).resolve().parents[1]
os.chdir(root)
out=root/"dist/local/stream-0.2.0"
out.mkdir(parents=True,exist_ok=True)
def cargo(package,target):
    args=["cargo","tree","--locked","--offline","-p",package,"--target",target,"-e","normal","--prefix","none","--format","{p}|{l}"]
    if package=="stream" and target=="aarch64-apple-darwin": args+=["--features","ui"]
    data=sp.check_output(args,text=True)
    result={}
    for line in data.splitlines():
        name,license=line.removesuffix(" (*)").split("|",1)
        ident=name.split(" (",1)[0]
        result[ident]=license or "review"
    return dict(sorted(result.items()))
def libraries(path):
    names=set()
    for file in sorted(path.iterdir()):
        if not file.is_file() or not os.access(file,os.X_OK): continue
        lines=sp.check_output(["otool","-L",file],text=True).splitlines()[1:]
        for line in lines:
            dep=line.strip().split(" (",1)[0]
            if dep and not dep.startswith(("/System/","/usr/lib/")):
                names.add(Path(dep).name)
    return sorted(names)
data={"scope":"Local development build. Rust normal dependencies include optional UI for macOS. License expressions are package metadata. Review bundled native code and platform terms separately.",
      "macOS":{"rust":cargo("stream","aarch64-apple-darwin"),"external":libraries(root/"target/Stream.app/Contents/MacOS")},
      "iOS":{"rust":cargo("stream-mobile","aarch64-apple-ios")},
      "simulator":{"rust":cargo("stream-mobile","aarch64-apple-ios-sim")},
      "Android":{"rust":cargo("stream-mobile","aarch64-linux-android")}}
if (root/"target/aarch64-unknown-linux-gnu/release/stream").exists():
    data["Linux-arm64-cli"]={"rust":cargo("stream","aarch64-unknown-linux-gnu"),
        "external":["glibc","ALSA","FFmpeg","ffplay","secret-tool","GStreamer (portal)","PipeWire (portal)"]}
if (root/"target/x86_64-pc-windows-gnu/release/stream.exe").exists():
    data["Windows-x64-cli"]={"rust":cargo("stream","x86_64-pc-windows-gnu"),
        "external":["Windows x64","FFmpeg","ffplay","native capture/player helpers (optional)"]}
with zipfile.ZipFile(out/"Stream-Android-arm64-debug.apk") as apk:
    data["Android"]["declared"]=re.findall(r'implementation\("([^"]+)"\)',(root/"mobile/android/app/build.gradle.kts").read_text())
    data["Android"]["native"]=sorted(name for name in apk.namelist() if name.endswith(".so"))
    data["Android"]["metadata"]=sorted(name for name in apk.namelist() if name.startswith("META-INF/") and name.endswith(".version"))
report=json.dumps(data,indent=2,ensure_ascii=False)+"\n"
if re.search(r'/Users/|/private/|/home/',report): raise ValueError("local path")
(out/"DEPENDENCIES.json").write_text(report)
print({k:len(v["rust"]) for k,v in data.items() if isinstance(v,dict)})
