#!/usr/bin/env python3
"""Copies the shared libraries of an AppDir and says which ones the system keeps providing.

usr/lib            always ours: FFmpeg, SDL3 and their private dependencies, found through RPATH.
usr/lib-fallback   one folder per library. AppRun uses a folder only when the system has no such file,
                   because drivers (VA-API, PipeWire, X11, Wayland) must match the system's own copy.
"""
from pathlib import Path
import re
import shutil
import subprocess
import sys

# These belong to the C library or to the graphics driver. A copy from another system breaks both.
SYSTEM = re.compile(
    r"^(ld-linux.*|libc|libm|libdl|libpthread|librt|libresolv|libutil|libanl|libnss_.*|"
    r"libGL|libGLX|libEGL|libGLdispatch|libGLESv2|libOpenGL|libgbm|libcuda|libnvidia.*)\.so"
)
OURS = re.compile(r"^(libav\w+|libsw\w+|libSDL3|libx264|libopus)\.so")


def needed(binary: Path) -> dict[str, Path]:
    found = {}
    for line in subprocess.check_output(["ldd", str(binary)], text=True).splitlines():
        match = re.match(r"\s*(\S+) => (.+?) \(0x", line)
        if match:
            found[match[1]] = Path(match[2])
        elif "not found" in line:
            raise SystemExit(f"{binary.name}: {line.strip()}")
    return found


def main() -> None:
    app = Path(sys.argv[1])
    own, fallback = app / "usr/lib", app / "usr/lib-fallback"
    own.mkdir(parents=True, exist_ok=True)
    fallback.mkdir(parents=True, exist_ok=True)
    binaries = [p for folder in ("usr/bin", "usr/libexec") for p in (app / folder).rglob("*")
                if p.is_file() and p.read_bytes()[:4] == b"\x7fELF"]
    libraries: dict[str, Path] = {}
    # ldd already follows the whole tree of dependencies.
    for binary in binaries:
        libraries.update(needed(binary))
    for name, source in sorted(libraries.items()):
        if SYSTEM.match(name):
            continue
        if OURS.match(name):
            target = own / name
        else:
            (fallback / name).mkdir(exist_ok=True)
            target = fallback / name / name
        shutil.copy2(source.resolve(), target)
        target.chmod(0o755)
        if OURS.match(name):
            subprocess.run(["patchelf", "--set-rpath", "$ORIGIN", str(target)], check=True)
    for binary in binaries:
        up = "/".join([".."] * (len(binary.relative_to(app / "usr").parts) - 1))
        subprocess.run(["patchelf", "--set-rpath", f"$ORIGIN/{up}/lib", str(binary)], check=True)
    print(f"own={len(list(own.iterdir()))} fallback={len(list(fallback.iterdir()))}")


if __name__ == "__main__":
    main()
