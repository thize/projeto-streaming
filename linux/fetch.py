"""Fetch pinned build/test inputs. Never install packages into the host system."""
import hashlib
import json
from pathlib import Path
import subprocess as sp

stage=Path("target/linux-deb")
def fetch(url, name, digest):
    dest=stage/name
    if not dest.exists():
        sp.run(["curl","-fsSL","--max-time","180","--retry","2",url,"-o",dest],check=True)
    if hashlib.sha256(dest.read_bytes()).hexdigest()!=digest:
        raise RuntimeError("Unexpected SHA-256 for "+name)
    return dest

for entry,digest in json.loads(Path("linux/guest-deps.json").read_text()).items():
    path=fetch("https://deb.debian.org/debian/"+entry,Path(entry).name,digest)
    name=next(s for s in sp.check_output(["bsdtar","-tf",path],text=True).splitlines() if s.startswith("data.tar"))
    with sp.Popen(["bsdtar","-xOf",path,name],stdout=sp.PIPE) as unpack:
        sp.run(["bsdtar","-x","-f","-","-C",stage/"sysroot"],stdin=unpack.stdout,check=True)
        if unpack.wait():raise RuntimeError("Could not unpack "+entry)
fetch("https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz","ffmpeg.tar.xz",
      "8c3850283eb25fa026482078a04051e0be17347b09ef81a0849bec15a96e002e")
