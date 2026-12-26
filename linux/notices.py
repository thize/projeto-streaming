#!/usr/bin/env python3
"""Puts in an AppDir the licences of everything that travels in it, and where its source is.

    python3 linux/notices.py APPDIR

usr/share/stream/licenses gets one file per system package, one folder per library built by build-deps.sh, one file
with the texts of the Rust crates, SOURCES.txt and components.json. The GPL asks for the first and the source, the
others for their notice.
"""
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TEXTS = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)", re.I)


def run(*command: str) -> str:
    return subprocess.run(command, check=True, capture_output=True, text=True, cwd=ROOT).stdout


def owner(library: Path) -> str | None:
    """The Debian package of a library, which older packages list without /usr."""
    for path in (str(library), str(library).removeprefix("/usr")):
        found = subprocess.run(["dpkg", "-S", path], capture_output=True, text=True)
        if not found.returncode:
            return found.stdout.split(": ")[0].split(",")[0]
    return None


def native(app: Path, out: Path, prefix: Path) -> dict:
    parts, missing = {}, []
    for copy in sorted([*(app / "usr/lib").iterdir(), *(app / "usr/lib-fallback").glob("*/*")]):
        if (prefix / "lib" / copy.name).exists():
            continue  # built by build-deps.sh
        found = run("sh", "-c", 'LD_LIBRARY_PATH= ldconfig -p | sed -n "s|.*\\t$1 .* => ||p" | head -1', "sh", copy.name).strip()
        package = owner(Path(found).resolve()) if found else None
        notice = Path("/usr/share/doc") / package.split(":")[0] / "copyright" if package else None
        if not notice or not notice.is_file():
            missing.append(copy.name)
            continue
        name = package.split(":")[0]
        shutil.copyfile(notice, out / f"{name}.txt")
        source, version = run("dpkg-query", "-W", "-f=${source:Package} ${source:Version}", package).split()
        part = parts.setdefault(name, {"source": source, "version": version, "libraries": []})
        part["libraries"].append(copy.name)
    if missing:
        raise SystemExit(f"sem aviso de licença: {', '.join(missing)}")
    return parts


def crates(out: Path) -> dict:
    host = re.search(r"^host: (\S+)", run("rustc", "-vV"), re.M)[1]
    data = json.loads(run("cargo", "metadata", "--locked", "--format-version=1", "--features=ui",
                          f"--filter-platform={host}", "--manifest-path=desktop/Cargo.toml"))
    known = {(p["name"], p["version"]): p for p in data["packages"]}
    used, texts = {}, {}
    tree = run("cargo", "tree", "--locked", "-p", "stream", "--features=ui", "-e", "normal", "--prefix=none",
               "--format={p}")
    for line in sorted(set(tree.splitlines())):
        found = re.match(r"(\S+) v(\S+)", line)
        if not found or not (package := known[found[1], found[2]])["source"]:
            continue  # ours
        name = f"{found[1]} {found[2]}"
        used[name] = package["license"] or "see its text"
        folder = Path(package["manifest_path"]).parent
        for file in sorted(f for f in folder.iterdir() if f.is_file() and TEXTS.match(f.name)):
            texts.setdefault(file.read_text(encoding="utf-8", errors="replace").strip(), []).append(name)
    with (out / "rust.txt").open("w", encoding="utf-8") as file:
        for name, terms in used.items():
            file.write(f"{name}: {terms}\n")
        silent = [name for name in used if not any(name in names for names in texts.values())]
        file.write(f"\nPublished without a text of their own: {', '.join(silent)}\n")
        for text, names in texts.items():
            file.write(f"\n{'=' * 80}\n{', '.join(names)}\n\n{text}\n")
    return used


def main() -> None:
    app = Path(sys.argv[1])
    out = app / "usr/share/stream/licenses"
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    prefix = Path(run("pkg-config", "--variable=prefix", "libavcodec").strip())
    built = prefix / "share/licenses"
    if not (built / "SOURCES.txt").is_file() or not shutil.which("dpkg"):
        # Only the container knows where each part came from. A package made outside of it is for local use.
        print("licenses=missing: package for local use only", file=sys.stderr)
        if os.environ.get("CI"):
            raise SystemExit(1)
        return
    shutil.copytree(built, out, dirs_exist_ok=True)
    system, rust = native(app, out, prefix), crates(out)
    with (out / "SOURCES.txt").open("a", encoding="utf-8") as file:
        for name in sorted({(p["source"], p["version"]) for p in system.values()}):
            file.write(f"{name[0]} {name[1]} https://launchpad.net/ubuntu/+source/{name[0]}/{name[1]}\n")
        file.write("Rust crates: https://crates.io/crates/NAME/VERSION, listed in rust.txt\n")
    (out / "components.json").write_text(json.dumps({"native": system, "rust": rust}, indent=1) + "\n")
    print(f"licenses={len(system)} system packages, {len(rust)} crates")


if __name__ == "__main__":
    main()
