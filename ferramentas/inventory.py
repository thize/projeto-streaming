"""List package metadata for local review. No signing keys, browser URLs or machine-specific paths."""
from hashlib import sha256
from pathlib import Path
import json, os, platform, re, subprocess as sp, zipfile

root = Path(__file__).resolve().parents[1]
os.chdir(root)

PATH_LEAK_RE = re.compile(r'(?i)(?:/Users/|/private/|/home/|[A-Z]:\\+Users\\+)')


def cargo(package, target, features=()):
    args = [
        "cargo",
        "tree",
        "--locked",
        "--offline",
        "-p",
        package,
        "--target",
        target,
        "-e",
        "normal",
        "--prefix",
        "none",
        "--format",
        "{p}|{l}",
    ]
    if features:
        args += ["--features", ",".join(features)]
    data = sp.check_output(args, text=True)
    result = {}
    for line in data.splitlines():
        if not line.strip() or "|" not in line:
            continue
        name, license_expr = line.removesuffix(" (*)").split("|", 1)
        ident = name.split(" (", 1)[0]
        result[ident] = license_expr or "review"
    return dict(sorted(result.items()))


def libraries(path):
    names = set()
    for file in sorted(path.iterdir()):
        if not file.is_file() or not os.access(file, os.X_OK):
            continue
        lines = sp.check_output(["otool", "-L", file], text=True).splitlines()[1:]
        for line in lines:
            dep = line.strip().split(" (", 1)[0]
            if dep and not dep.startswith(("/System/", "/usr/lib/")):
                names.add(Path(dep).name)
    return sorted(names)


def installed_targets():
    try:
        out = sp.check_output(["rustup", "target", "list", "--installed"], text=True)
        return {line.strip() for line in out.splitlines() if line.strip()}
    except (OSError, sp.CalledProcessError):
        return set()


def windows_artifacts():
    rel_paths = [
        "target/distribution/stream.exe",
        "target/distribution/launcher.exe",
        "target/distribution/engine.dll",
        "target/native/stream_video.dll",
        "target/native/capture.exe",
        "target/native/scene.exe",
        "dist/stream-0.2.0-windows-x64.zip",
    ]
    items = []
    for rel in rel_paths:
        p = root / rel
        if p.is_file():
            raw = p.read_bytes()
            items.append(
                {
                    "path": rel,
                    "exists": True,
                    "size": len(raw),
                    "sha256": sha256(raw).hexdigest(),
                }
            )
        else:
            items.append({"path": rel, "exists": False})
    return items


def run_windows():
    out = root / "evidencias/windows/inventory.json"
    out.parent.mkdir(parents=True, exist_ok=True)
    targets = installed_targets()

    data = {
        "scope": "Local Windows development build. Rust normal dependencies include optional UI for Windows x64. License expressions are package metadata. Review bundled native code and platform terms separately.",
        "Windows-x64": {
            "target": "x86_64-pc-windows-msvc",
            "rust": cargo("stream", "x86_64-pc-windows-msvc", features=("ui",)),
            "external": ["Windows x64", "D3D11/DXGI/WASAPI/DPAPI"],
            "optional": [
                "FFmpeg",
                "ViGEmBus",
                "VB-CABLE",
                "OBS Virtual Camera",
                "MttVDD",
            ],
            "artifacts": windows_artifacts(),
        },
        "engine": {
            "target": "x86_64-pc-windows-msvc",
            "rust": cargo("engine", "x86_64-pc-windows-msvc"),
        },
        "stream-access": {
            "target": "x86_64-pc-windows-msvc",
            "rust": cargo("stream-access", "x86_64-pc-windows-msvc"),
        },
        "mobile-windows": {
            "target": "x86_64-pc-windows-msvc",
            "rust": cargo("stream-mobile", "x86_64-pc-windows-msvc"),
        },
    }
    if "aarch64-linux-android" in targets:
        android = {
            "target": "aarch64-linux-android",
            "rust": cargo("stream-mobile", "aarch64-linux-android"),
        }
        gradle = root / "mobile/android/app/build.gradle.kts"
        if gradle.is_file():
            android["declared"] = re.findall(
                r'implementation\("([^"]+)"\)', gradle.read_text(encoding="utf-8")
            )
        data["Android"] = android

    report = json.dumps(data, indent=2, ensure_ascii=False) + "\n"
    if PATH_LEAK_RE.search(report):
        raise ValueError("local path")
    out.write_text(report, encoding="utf-8")
    print({k: len(v["rust"]) for k, v in data.items() if isinstance(v, dict) and "rust" in v})


def run_macos():
    out = root / "dist/local/stream-0.2.0"
    out.mkdir(parents=True, exist_ok=True)
    data = {
        "scope": "Local development build. Rust normal dependencies include optional UI for macOS. License expressions are package metadata. Review bundled native code and platform terms separately.",
        "macOS": {
            "rust": cargo("stream", "aarch64-apple-darwin", features=("ui",)),
            "external": libraries(root / "target/Stream.app/Contents/MacOS"),
        },
        "iOS": {"rust": cargo("stream-mobile", "aarch64-apple-ios")},
        "simulator": {"rust": cargo("stream-mobile", "aarch64-apple-ios-sim")},
        "Android": {"rust": cargo("stream-mobile", "aarch64-linux-android")},
    }
    if (root / "target/aarch64-unknown-linux-gnu/release/stream").exists():
        data["Linux-arm64-cli"] = {
            "rust": cargo("stream", "aarch64-unknown-linux-gnu"),
            "external": [
                "glibc",
                "ALSA",
                "FFmpeg",
                "ffplay",
                "secret-tool",
                "GStreamer (portal)",
                "PipeWire (portal)",
            ],
        }
    if (root / "target/x86_64-pc-windows-gnu/release/stream.exe").exists():
        data["Windows-x64-cli"] = {
            "rust": cargo("stream", "x86_64-pc-windows-gnu"),
            "external": [
                "Windows x64",
                "FFmpeg",
                "ffplay",
                "native capture/player helpers (optional)",
            ],
        }
    with zipfile.ZipFile(out / "Stream-Android-arm64-debug.apk") as apk:
        data["Android"]["declared"] = re.findall(
            r'implementation\("([^"]+)"\)',
            (root / "mobile/android/app/build.gradle.kts").read_text(),
        )
        data["Android"]["native"] = sorted(
            name for name in apk.namelist() if name.endswith(".so")
        )
        data["Android"]["metadata"] = sorted(
            name
            for name in apk.namelist()
            if name.startswith("META-INF/") and name.endswith(".version")
        )
    report = json.dumps(data, indent=2, ensure_ascii=False) + "\n"
    if PATH_LEAK_RE.search(report):
        raise ValueError("local path")
    (out / "DEPENDENCIES.json").write_text(report)
    print({k: len(v["rust"]) for k, v in data.items() if isinstance(v, dict)})


if platform.system() == "Windows":
    run_windows()
else:
    run_macos()
