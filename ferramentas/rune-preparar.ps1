# Rodar da raiz do projeto com dist/local e o SDK do player já preparados.
$ErrorActionPreference='Stop'
$rev='974a6c17c2a99c0d04e817ebe3fb7d29394bd37b'
if ((git -C target/rune-src rev-parse HEAD) -ne $rev) { throw "Revisão esperada $rev" }
$p='target/rune-src/crates/rune-media-surface/src/native_surface/windows_tests.rs'
$s=Get-Content $p -Raw
if (!$s.Contains('RUNE_NV12_BRIDGE_OK')) {
  $s=$s.Replace('// 2. Shared D3D11 P010','eprintln!("RUNE_NV12_BRIDGE_OK"); // 2. Shared D3D11 P010').Replace('assert_eq!(frame.format(), Format::P010Video);','assert_eq!(frame.format(), Format::P010Video); eprintln!("RUNE_P010_DIRECT");')
  Set-Content $p $s -NoNewline -Encoding utf8
}
New-Item -ItemType Directory -Force target/rune-check/windows,target/rune-check/target/native | Out-Null
Copy-Item dist/local/native/*.dll target/rune-check/target/native
Copy-Item dist/local/stream.exe target/rune-check/target
Copy-Item windows/build.cmd target/rune-check/windows
$env:STREAM_SDK=(Resolve-Path target/ffmpeg-sdk/ffmpeg-9.1-full_build-shared).Path
(Get-Content windows/native.cpp -Raw).Replace('GetDesc(&td);','GetDesc(&td); fprintf(stderr,"misc=%u bind=%u array=%u\n",td.MiscFlags,td.BindFlags,td.ArraySize);') | Set-Content target/rune-check/windows/native.cpp
./target/rune-check/windows/build.cmd
if ($LASTEXITCODE) { throw 'Erro na compilação da ponte instrumentada' }

