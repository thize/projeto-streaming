# Preserve the previous zip and dist/local. Package our own binaries only.
$ErrorActionPreference='Stop'
Set-Location "$PSScriptRoot/../.."
$dest="target/desktop-package"
$archive="dist/stream-0.2.0-desktop-windows-x64.zip"
New-Item -ItemType Directory -Force "$dest/native" | Out-Null
if(!(Test-Path target/native/stream_video.dll)){throw 'run windows/build.cmd first'}

Copy-Item target/distribution/stream.exe,target/distribution/launcher.exe,target/distribution/engine.dll,dist/local/deps.csv $dest
Copy-Item target/native/stream_video.dll,target/native/capture.exe,target/native/scene.exe "$dest/native"
Copy-Item docs/20-player.md,docs/21-lan.md,docs/22-rede.md,docs/23-windows.md,docs/24-macos.md,docs/25-web.md,ferramentas/campo.ps1,ferramentas/dispositivos.ps1,ferramentas/m3-field.py $dest
Copy-Item docs/13-execucao-v2.md "$dest/GUIA.md"
Copy-Item experimentos/ui/RAW1.md,experimentos/ui/scene-test.ps1 $dest
Copy-Item experimentos/ui/ENGINE.md "$dest/LEIA-ME.md"
$files=@('20-player.md','21-lan.md','22-rede.md','23-windows.md','24-macos.md','25-web.md','campo.ps1','dispositivos.ps1','m3-field.py','stream.exe','launcher.exe','engine.dll','native/stream_video.dll','native/capture.exe','native/scene.exe','scene-test.ps1','RAW1.md','GUIA.md','LEIA-ME.md','deps.csv')
$hashes=foreach($file in $files){@{file=$file;sha256=(Get-FileHash "$dest/$file").Hash}}
$hashes | ConvertTo-Json | Set-Content "$dest/binarios.json"
if ((Get-ChildItem $dest -File -Recurse).Count -ne $files.Count+1){throw 'extra package files'}
Compress-Archive -Path "$dest/*" -DestinationPath $archive -Force
Expand-Archive -LiteralPath $archive -DestinationPath target/desktop-extract -Force
foreach($h in $hashes){
    if((Get-FileHash ("target/desktop-extract/"+$h.file)).Hash -ne $h.sha256){throw 'hash mismatch'}
}
New-Item -Type Directory -Force evidencias/desktop | Out-Null
Copy-Item "$dest/binarios.json" evidencias/desktop/binarios.json
$env:STREAM_SECONDS='2'
foreach($transport in '1','0'){
    $env:STREAM_RELIABLE=$transport
    & ./target/desktop-extract/stream.exe check
    if($LASTEXITCODE){throw "check failed $transport"}
}






