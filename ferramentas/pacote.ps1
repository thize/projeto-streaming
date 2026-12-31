# Gera o instalador unico dist/local/Stream-Setup-x64.exe.
# Antes: windows\build.cmd e cargo build --locked --profile distribution --features ui,
# num Developer PowerShell x64 do Visual Studio. Requer o Inno Setup 6.
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."

function Assert-MZHeader([string]$Path) {
    $fs = [IO.File]::OpenRead((Resolve-Path -LiteralPath $Path).ProviderPath)
    try {
        $buf = New-Object byte[] 2
        if ($fs.Read($buf, 0, 2) -ne 2 -or $buf[0] -ne 0x4D -or $buf[1] -ne 0x5A) {
            throw "Cabecalho MZ invalido em $Path"
        }
    } finally {
        $fs.Dispose()
    }
}

$stage = 'target/installer-payload'
if (Test-Path -LiteralPath $stage) {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
New-Item -Force -ItemType Directory "$stage/native" | Out-Null

Copy-Item -LiteralPath 'target/distribution/stream.exe', 'target/distribution/launcher.exe', 'target/distribution/engine.dll' -Destination $stage
Copy-Item -LiteralPath 'target/native/stream_video.dll', 'target/native/capture.exe', 'target/native/scene.exe' -Destination "$stage/native"

# Runtime do Visual C++ ao lado dos executaveis: o PC do usuario nao precisa ter nada instalado.
if (!$env:VCToolsRedistDir) { throw 'Use um Developer PowerShell x64 do Visual Studio.' }
foreach ($dll in @('vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll')) {
    $source = Get-ChildItem -Path (Join-Path $env:VCToolsRedistDir "x64\Microsoft.VC*.CRT\$dll") | Select-Object -First 1
    if (!$source) { throw "Ausente $dll em $env:VCToolsRedistDir" }
    Copy-Item -LiteralPath $source.FullName -Destination $stage
}

Copy-Item -LiteralPath 'desktop/assets/stream.ico' -Destination "$stage/Stream.ico"
foreach ($setupFile in @('Iniciar.cmd', 'Preparar.cmd', 'Preparar.ps1', 'pacotes.txt', 'CONTINUAR.md')) {
    $raw = [IO.File]::ReadAllText((Resolve-Path "windows/setup/$setupFile").ProviderPath, [Text.UTF8Encoding]::new($false))
    $crlf = ($raw -replace "`r`n", "`n") -replace "`n", "`r`n"
    [IO.File]::WriteAllText((Join-Path (Resolve-Path $stage) $setupFile), $crlf, [Text.UTF8Encoding]::new($false))
}

$manifest = Get-Content -LiteralPath 'desktop/Cargo.toml' -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw 'Versao ausente em desktop/Cargo.toml' }
$version = $Matches[1]
[IO.File]::WriteAllText((Join-Path (Resolve-Path $stage) 'versao.txt'), "$version`r`n")

foreach ($item in @('stream.exe', 'launcher.exe', 'engine.dll', 'native/stream_video.dll', 'native/capture.exe', 'native/scene.exe')) {
    Assert-MZHeader (Join-Path $stage $item)
}

# Copia local para rodar sem instalar, com o FFmpeg do SDK.
New-Item -Force -ItemType Directory 'dist/local/native' | Out-Null
Get-ChildItem -LiteralPath $stage -File | Copy-Item -Destination 'dist/local' -Force
Get-ChildItem -LiteralPath "$stage/native" -File | Copy-Item -Destination 'dist/local/native' -Force
$sdk = if ($env:STREAM_SDK) { $env:STREAM_SDK } else { 'target/ffmpeg-sdk/ffmpeg-9.1-full_build-shared' }
if (Test-Path -LiteralPath "$sdk/bin") {
    Copy-Item -Path "$sdk/bin/*.dll", "$sdk/bin/ff*.exe" -Destination 'dist/local/native' -Force
    # Mesmo marcador que o Preparar.ps1 grava; sem ele a verificacao diz que falta o video.
    $ffmpeg = Get-Content -LiteralPath 'windows/setup/pacotes.txt' | Where-Object { $_ -like 'ffmpeg.zip|*' }
    Set-Content -LiteralPath 'dist/local/native/ffmpeg.sha256' -Value $ffmpeg.Split('|')[2] -Encoding Ascii
}

$iscc = (Get-Command iscc -ErrorAction SilentlyContinue).Source
if (!$iscc) {
    $iscc = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") |
        Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
}
if (!$iscc) { throw 'Instale o Inno Setup 6 (winget install JRSoftware.InnoSetup).' }
& $iscc "/DPayload=$((Resolve-Path $stage).ProviderPath)" 'windows\setup\Stream.iss'
if ($LASTEXITCODE -ne 0) { throw 'O Inno Setup falhou.' }

$installer = 'dist/local/Stream-Setup-x64.exe'
$digest = (Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host "Stream $version  $installer"
Write-Host "SHA-256 $digest"
