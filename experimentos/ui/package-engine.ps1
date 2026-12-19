# Preserve the previous zip and dist/local. Package our own binaries only.
$ErrorActionPreference='Stop'
Set-Location "$PSScriptRoot/../.."
$dest="target/engine-package"
$archive="dist/stream-0.2.0-engine-windows-x64.zip"
New-Item -ItemType Directory -Force "$dest/native" | Out-Null
& ./windows/build.cmd
if($LASTEXITCODE){throw 'native bridge failed'}
if((Get-FileHash target/distribution/stream.exe).Hash -ne (Get-FileHash target/ui-ab/target/fast.exe).Hash){throw 'different executable from comparison'}
Copy-Item target/distribution/stream.exe,dist/local/launcher.exe,dist/local/engine.dll,dist/local/deps.csv $dest
Copy-Item target/native/stream_video.dll,target/native/capture.exe,target/native/scene.exe "$dest/native"
Copy-Item docs/13-execucao-v2.md "$dest/GUIA.md"
Copy-Item experimentos/ui/RAW1.md,experimentos/ui/scene-test.ps1 $dest
Copy-Item experimentos/ui/ENGINE.md "$dest/LEIA-ME.md"
$files=@('stream.exe','launcher.exe','engine.dll','native/stream_video.dll','native/capture.exe','native/scene.exe','scene-test.ps1','RAW1.md','GUIA.md','LEIA-ME.md','deps.csv')
$hashes=foreach($file in $files){@{file=$file;sha256=(Get-FileHash "$dest/$file").Hash}}
$hashes | ConvertTo-Json | Set-Content "$dest/binarios.json"
if ((Get-ChildItem $dest -File -Recurse).Count -ne $files.Count+1){throw 'extra package files'}
Compress-Archive -Path "$dest/*" -DestinationPath $archive -Force
Expand-Archive -LiteralPath $archive -DestinationPath target/engine-extract -Force
foreach($h in $hashes){
    if((Get-FileHash ("target/engine-extract/"+$h.file)).Hash -ne $h.sha256){throw 'hash mismatch'}
}
Copy-Item "$dest/binarios.json" evidencias/engine-ready/binarios.json
$env:STREAM_SECONDS='2'
foreach($transport in '1','0'){
    $env:STREAM_RELIABLE=$transport
    & ./target/engine-extract/stream.exe check
    if($LASTEXITCODE){throw "check failed $transport"}
}



