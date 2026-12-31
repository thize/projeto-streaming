"""Package only build inputs. Do not include simulator state, keys, build logs or generated IDE metadata."""
import argparse
import filecmp
import os
import stat
import subprocess
import tempfile
from pathlib import Path
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--verify-offline", action="store_true",
                    help="Rebuild the archive and run Rust tests in an empty target directory")
args = parser.parse_args()
root = Path(__file__).resolve().parents[1]
os.chdir(root)
paths = ["Cargo.toml","Cargo.lock","rust-toolchain.toml","access","desktop","engine","macos","mobile","linux",
         "windows/capture.cpp","windows/capture_route.h","windows/capture_route_test.cpp",
         "windows/test-capture-route.sh","windows/decode_retry.h","windows/decode_retry_test.cpp","windows/capture_pace.h","windows/capture_pace_test.cpp","windows/host_cursor.h","windows/host_cursor_test.cpp","windows/pointer_hold.h","windows/pointer_hold_test.cpp","windows/host_traits.h","windows/host_traits_test.cpp","windows/nv12.h","windows/engine_pipe.h","windows/curtain.h","windows/quiet.h",
         "web/built","web/index.html","web/tv.html","web/package-lock.json","web/app.ts","web/tv.ts","web/package.json","web/tsconfig.json","web/tsconfig.tv.json",
         "ferramentas/m2-dxgi.py","ferramentas/m2-dxgi-test.py","ferramentas/m2-dxgi.md","ferramentas/m2-dxgi-bars.html",
         "ferramentas/inventory.py","ferramentas/g08-field.py","ferramentas/g08-field-test.py","ferramentas/m7-room.py","ferramentas/m3-loopback.py","ferramentas/m3-repeatability.py","ferramentas/m3-repair.py","ferramentas/m3-resume.py","ferramentas/j06-interop.py","ferramentas/mobile-source.py","ferramentas/browser-turn.py","ferramentas/m7_lab.py",
         "ferramentas/wire-test.py","ferramentas/abi-test.py","ferramentas/agent-test.py",
         "docs/01-produto.md","docs/07-roadmap.md","docs/25-web.md","docs/29-linux.md","planejamento.json","roadmap.html","ferramentas/gerar.mjs","ferramentas/painel.html","docs/08-backlog.md","web/browser-test.mjs","web/input-test.mjs","web/roadmap-test.mjs","web/lab.mjs","docs/30-guia-rapido.md","docs/27-mobile.md","docs/28-validacao-local.md","docs/24-macos.md"]
manifest = root / "source-files.txt"
if (root / ".git").exists():
    tracked = subprocess.check_output(["git","ls-files","-z","--cached","--others","--exclude-standard","--",*paths])
    files = sorted(set(Path(os.fsdecode(name)) for name in tracked.split(b"\0") if name))
else:
    files = [Path(name) for name in manifest.read_text().splitlines()]
    allowed = {Path(path) for path in paths}
    for path in files:
        if not path.resolve().is_relative_to(root) or not ({path, *path.parents} & allowed):
            raise ValueError(path)
output = root/"dist/local/stream-0.2.0/Stream-Sources.zip"
output.parent.mkdir(parents=True,exist_ok=True)
with ZipFile(output,"w",compression=ZIP_DEFLATED) as z:
    index = ZipInfo("stream/source-files.txt")
    index.external_attr = (stat.S_IFREG | 0o644) << 16
    z.writestr(index, "".join(f"{path.as_posix()}\n" for path in files))
    for path in files:
        if path.is_symlink() or not path.is_file():
            raise ValueError(path)
        if path.suffix not in {".rs",".toml",".lock",".java",".kt",".kts",".m",".mm",".cpp",".swift",".c",".h",".sh",".py",".png",".ico",".rc",".svg",".json",".ts",".js",".mjs",".xml",".properties",".html",".plist",".md",".desktop",".yml",".bat",".rules"} and path.name not in {"AppRun","Containerfile","gradlew","CMakeLists.txt","gradle-wrapper.jar"}:
            raise ValueError(path)
        entry=ZipInfo("stream/"+path.as_posix())
        entry.external_attr=(stat.S_IFREG | (0o755 if os.access(path,os.X_OK) else 0o644)) << 16
        z.writestr(entry,path.read_bytes(),compress_type=ZIP_DEFLATED)
(root/"target").mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=root/"target") as temp:
    with ZipFile(output) as z:
        assert z.testzip() is None
        z.extractall(temp)
        # Python's extractall does not restore executable bits.
        for entry in z.infolist():
            if (entry.external_attr >> 16) & 0o111:
                (Path(temp)/entry.filename).chmod(0o755)
    project=Path(temp)/"stream"
    for file in ["mobile/android/gradlew","mobile/ios/project.yml","mobile/Stream.h","macos/Client.swift","macos/Host.swift","web/built/app.js","web/tv.html","linux/stream.png",
                 "desktop/assets/stream.png","desktop/assets/stream-96.png","desktop/assets/stream.ico","desktop/assets/stream.rc"]:
        assert (project/file).is_file(), file
    subprocess.run(["cargo","metadata","--no-deps","--locked","--format-version","1"],cwd=project,stdout=subprocess.DEVNULL,check=True)
    if args.verify_offline:
        env = dict(os.environ, CARGO_TARGET_DIR=str(Path(temp)/"build"), CARGO_NET_OFFLINE="true")
        env.setdefault("CARGO_BUILD_JOBS", "3")
        env.setdefault("CARGO_PROFILE_TEST_DEBUG", "0")
        subprocess.run(["node", "ferramentas/gerar.mjs"], cwd=project, env=env, check=True)
        subprocess.run(["python3", "ferramentas/mobile-source.py"], cwd=project, env=env, check=True)
        if not filecmp.cmp(output, project/output.relative_to(root), shallow=False):
            raise RuntimeError("Source archive differs after regeneration")
        subprocess.run(["cargo", "test", "--workspace", "--offline", "--locked", "--all-features"],
                       cwd=project, env=env, check=True)
        print("OK reproducible archive and offline tests with empty build directory")
print(output.name,len(files))
