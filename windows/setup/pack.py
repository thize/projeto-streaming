"""Build a standalone Windows handoff without modifying the base distribution."""
from argparse import ArgumentParser
from hashlib import sha256
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

here = Path(__file__).resolve().parent
root = here.parents[1]
parser = ArgumentParser()
parser.add_argument('binaries', type=Path, help='Directory containing the rebuilt release executables')
parser.add_argument('archive', type=Path, help='New archive to create')
parser.add_argument('--base', type=Path, default=root / 'dist/local/Stream-Windows-x64.zip')
parser.add_argument('--native', type=Path, default=None, help='Directory containing capture.exe, stream_video.dll, and scene.exe')
args = parser.parse_args()

files: dict[str, bytes] = {}
if args.native is not None:
    for name in ('capture.exe', 'stream_video.dll', 'scene.exe'):
        files[f'native/{name}'] = (args.native / name).read_bytes()
    engine_path = args.binaries / 'engine.dll'
    if engine_path.is_file():
        files['engine.dll'] = engine_path.read_bytes()
    deps_path = next(
        (p for p in (args.binaries / 'deps.csv', root / 'runs/deps.csv', root / 'dist/local/deps.csv') if p.is_file()),
        None,
    )
    if deps_path is not None:
        files['deps.csv'] = deps_path.read_bytes()
    missing_from_local = [k for k in ('engine.dll', 'deps.csv') if k not in files]
    if missing_from_local:
        if args.archive.resolve() == args.base.resolve():
            parser.error('Choose a new archive path')
        with ZipFile(args.base) as base:
            for k in missing_from_local:
                files[k] = base.read(k)
else:
    if args.archive.resolve() == args.base.resolve():
        parser.error('Choose a new archive path')
    with ZipFile(args.base) as base:
        files = {
            name: base.read(name)
            for name in ('native/capture.exe', 'native/stream_video.dll', 'native/scene.exe', 'engine.dll', 'deps.csv')
        }

for name in ('launcher.exe', 'stream.exe'):
    files[name] = (args.binaries / name).read_bytes()
for name in ('Iniciar.cmd', 'Preparar.cmd', 'Preparar.ps1', 'pacotes.txt', 'Atualizar.ps1', 'CONTINUAR.md'):
    files[name] = (here / name).read_text(encoding='utf-8').replace('\n', '\r\n').encode('utf-8')
for name in ('23-windows.md', '24-macos.md', '30-guia-rapido.md'):
    files[name] = (root / 'docs' / name).read_bytes().replace(b'../windows/setup/', b'')
for name, data in files.items():
    if name.endswith(('.exe', '.dll')) and data[:2] != b'MZ':
        raise ValueError(name)
files['SHA256SUMS.txt'] = ''.join(
    f'{sha256(data).hexdigest()}  {name}\r\n' for name, data in sorted(files.items())
).encode('utf-8')
args.archive.parent.mkdir(exist_ok=True, parents=True)
with ZipFile(args.archive, 'w', ZIP_DEFLATED) as out:
    for name, data in files.items():
        out.writestr(name, data)
with ZipFile(args.archive) as out:
    assert out.testzip() is None
    for name, data in files.items():
        assert out.read(name) == data
print(sha256(args.archive.read_bytes()).hexdigest(), args.archive)
