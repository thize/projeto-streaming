"""Portable build inputs only, without runtime state, private profiles or third-party binaries."""
from pathlib import Path
from zipfile import ZipFile,ZIP_DEFLATED
root=Path(__file__).resolve().parents[1]
files=['desktop/assets/stream.png','desktop/assets/stream-96.png','mobile/ios/Stream/AccessForm.swift',
       'mobile/Cargo.toml','Cargo.toml','Cargo.lock','rust-toolchain.toml','docs/21-lan.md','docs/24-macos.md','docs/25-web.md',
       'web/app.ts','web/index.html','web/tsconfig.json','web/tv.ts','web/tv.html','web/tsconfig.tv.json','web/package.json','web/package-lock.json','web/browser-test.mjs']
for folder in ('access','desktop','engine','macos','mobile/src','web/built'):
    files.extend(str(p.relative_to(root)) for p in (root/folder).rglob('*') if p.is_file() and p.suffix in {'.h','.toml','.rs','.swift','.m','.mm','.sh','.plist','.js'})
path=root/'dist'/'stream-0.2.0-macos-source.zip'
path.parent.mkdir(exist_ok=True)
with ZipFile(path,'w',ZIP_DEFLATED) as bundle:
    for f in sorted(set(files)):
        data=(root/f).read_bytes()
        if f.endswith('.sh'):data=data.replace(b'\r\n',b'\n')
        bundle.writestr('stream/'+Path(f).as_posix(),data)
with ZipFile(path) as z:
    assert z.testzip() is None
    assert {'stream/macos/validate.sh','stream/web/built/app.js','stream/desktop/src/main.rs','stream/engine/src/lib.rs'}<=set(z.namelist())
    print(path.name,len(z.namelist()))
