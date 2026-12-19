$ErrorActionPreference='Stop'
Set-Location "$PSScriptRoot/.."
$dest="dist/local"
$sdk=if ($env:STREAM_SDK) {$env:STREAM_SDK} else {"target/ffmpeg-sdk/ffmpeg-9.1-full_build-shared"}
New-Item -Force -ItemType Directory "$dest/native" | Out-Null
Copy-Item -LiteralPath target/distribution/stream.exe,target/distribution/launcher.exe,target/distribution/engine.dll -Destination $dest
Copy-Item -LiteralPath target/native/stream_video.dll -Destination "$dest/native"
Copy-Item -Path "$sdk/bin/*.dll" -Destination "$dest/native"
Copy-Item -LiteralPath docs/13-execucao-v2.md -Destination "$dest/LEIA-ME.md"
Copy-Item -LiteralPath runs/deps.csv -Destination "$dest/deps.csv"
$files=@('stream.exe','launcher.exe','engine.dll','native/stream_video.dll')
$hashes=foreach ($item in $files) {
    @{file=$item;sha256=(Get-FileHash "$dest/$item").Hash}
}
$hashes | ConvertTo-Json | Set-Content "$dest/binarios.json"
$archive='dist/stream-0.2.0-windows-x64.zip'
# Do not include third-party DLLs in the compressed distribution.
$stage='target/zip-v2'
New-Item -ItemType Directory -Force "$stage/native" | Out-Null
Copy-Item -LiteralPath "$dest/native/stream_video.dll" -Destination "$stage/native"
Copy-Item -LiteralPath "$dest/stream.exe","$dest/launcher.exe","$dest/engine.dll","$dest/LEIA-ME.md","$dest/binarios.json","$dest/deps.csv" -Destination $stage
Compress-Archive -Force -Path "$stage/*" -DestinationPath $archive
Expand-Archive -Force -LiteralPath $archive -DestinationPath target/zip-test-v2
foreach($hash in $hashes) {
    if ((Get-FileHash ("target/zip-test-v2/"+$hash.file)).Hash -ne $hash.sha256){throw "hash divergente"}
}
$env:STREAM_SECONDS='2'
target/zip-test-v2/stream.exe check
if ($LASTEXITCODE -ne 0) {throw 'erro no smoke test'}

