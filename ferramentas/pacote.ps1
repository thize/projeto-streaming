$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."

function Get-Sha256Hex([string]$Path) {
    $full = (Resolve-Path -LiteralPath $Path).ProviderPath
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $stream = $null
    try {
        $stream = [System.IO.File]::OpenRead($full)
        $bytes = $sha.ComputeHash($stream)
        return ([System.BitConverter]::ToString($bytes)).Replace('-', '').ToLowerInvariant()
    } finally {
        if ($null -ne $stream) { $stream.Dispose() }
        if ($null -ne $sha) { $sha.Dispose() }
    }
}

function Assert-MZHeader([string]$Path) {
    $fs = [IO.File]::OpenRead($Path)
    try {
        $buf = New-Object byte[] 2
        if ($fs.Read($buf, 0, 2) -ne 2 -or $buf[0] -ne 0x4D -or $buf[1] -ne 0x5A) {
            throw "Cabecalho MZ invalido em $Path"
        }
    } finally {
        $fs.Dispose()
    }
}

$dest = 'dist/local'
$sdk = if ($env:STREAM_SDK) { $env:STREAM_SDK } else { 'target/ffmpeg-sdk/ffmpeg-9.1-full_build-shared' }
$stage = 'target/zip-v2'
$verifyDir = 'target/zip-verify-fresh'
$archive = 'dist/stream-0.2.1-windows-x64.zip'

if (Test-Path -LiteralPath $stage) {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
if (Test-Path -LiteralPath $verifyDir) {
    Remove-Item -LiteralPath $verifyDir -Recurse -Force
}

New-Item -Force -ItemType Directory "$dest/native" | Out-Null
New-Item -Force -ItemType Directory "$stage/native" | Out-Null

# Stage redistributable binaries (excluding third-party FFmpeg DLLs from the ZIP).
Copy-Item -LiteralPath 'target/distribution/stream.exe', 'target/distribution/launcher.exe', 'target/distribution/engine.dll' -Destination $stage
Copy-Item -LiteralPath 'target/native/stream_video.dll', 'target/native/capture.exe', 'target/native/scene.exe' -Destination "$stage/native"

# Stage setup scripts, docs, and dependency metadata.
foreach ($setupFile in @('Iniciar.cmd', 'Preparar.cmd', 'Preparar.ps1', 'Atualizar.ps1', 'CONTINUAR.md')) {
    $raw = [IO.File]::ReadAllText((Join-Path 'windows/setup' $setupFile), [Text.UTF8Encoding]::new($false))
    $crlf = ($raw -replace "`r`n", "`n") -replace "`n", "`r`n"
    [IO.File]::WriteAllText((Join-Path $stage $setupFile), $crlf, [Text.UTF8Encoding]::new($false))
}
foreach ($docFile in @('23-windows.md', '24-macos.md', '30-guia-rapido.md')) {
    $raw = [IO.File]::ReadAllText((Join-Path 'docs' $docFile), [Text.UTF8Encoding]::new($false))
    $normalized = $raw.Replace('../windows/setup/', '')
    [IO.File]::WriteAllText((Join-Path $stage $docFile), $normalized, [Text.UTF8Encoding]::new($false))
}
Copy-Item -LiteralPath 'docs/13-execucao-v2.md' -Destination "$stage/LEIA-ME.md"
Copy-Item -LiteralPath 'runs/deps.csv' -Destination "$stage/deps.csv"

$binFiles = @(
    'stream.exe',
    'launcher.exe',
    'engine.dll',
    'native/stream_video.dll',
    'native/capture.exe',
    'native/scene.exe'
)
foreach ($item in $binFiles) {
    Assert-MZHeader (Join-Path $stage $item)
}

$hashes = foreach ($item in $binFiles) {
    [pscustomobject]@{
        file   = $item
        sha256 = Get-Sha256Hex (Join-Path $stage $item)
    }
}
$binariosJson = ($hashes | ConvertTo-Json) + "`n"
[IO.File]::WriteAllText((Join-Path $stage 'binarios.json'), $binariosJson, [Text.UTF8Encoding]::new($false))

$stageFull = [IO.Path]::GetFullPath($stage).TrimEnd('\') + '\'
$sumEntries = Get-ChildItem -LiteralPath $stage -Recurse -File | ForEach-Object {
    $rel = $_.FullName.Substring($stageFull.Length).Replace('\', '/')
    $digest = Get-Sha256Hex $_.FullName
    [pscustomobject]@{ Rel = $rel; Line = "$digest  $rel" }
} | Sort-Object Rel
$sumsContent = (($sumEntries | ForEach-Object { $_.Line }) -join "`r`n") + "`r`n"
[IO.File]::WriteAllText((Join-Path $stage 'SHA256SUMS.txt'), $sumsContent, [Text.UTF8Encoding]::new($false))

# Populate dist/local for local execution (including third-party FFmpeg binaries).
Get-ChildItem -LiteralPath $stage -File | Copy-Item -Destination $dest -Force
Get-ChildItem -LiteralPath "$stage/native" -File | Copy-Item -Destination "$dest/native" -Force
if (Test-Path -LiteralPath "$sdk/bin") {
    Copy-Item -Path "$sdk/bin/*.dll" -Destination "$dest/native" -Force
    foreach ($tool in @('ffmpeg.exe', 'ffprobe.exe', 'ffplay.exe')) {
        $toolPath = Join-Path "$sdk/bin" $tool
        if (Test-Path -LiteralPath $toolPath) {
            Copy-Item -LiteralPath $toolPath -Destination "$dest/native" -Force
        }
    }
}

Compress-Archive -Force -Path "$stage/*" -DestinationPath $archive
Expand-Archive -Force -LiteralPath $archive -DestinationPath $verifyDir

# Ensure third-party FFmpeg DLLs and executables were not bundled into the redistributable ZIP.
$forbidden = @(Get-ChildItem -LiteralPath $verifyDir -Recurse -File | Where-Object {
    $_.Name -like 'av*.dll' -or $_.Name -like 'ffmpeg*.exe' -or $_.Name -like 'ffprobe*.exe' -or $_.Name -like 'ffplay*.exe'
})
if ($forbidden.Count -gt 0) {
    throw "Binarios de terceiros do FFmpeg nao devem estar no ZIP redistribuivel: $(($forbidden.Name) -join ', ')"
}

foreach ($hash in $hashes) {
    $actual = Get-Sha256Hex (Join-Path $verifyDir $hash.file)
    if ($actual -ne $hash.sha256) {
        throw "Hash divergente em binarios.json para $($hash.file)"
    }
}

foreach ($line in [IO.File]::ReadAllLines((Join-Path $verifyDir 'SHA256SUMS.txt'))) {
    if ([string]::IsNullOrWhiteSpace($line)) { continue }
    if ($line -notmatch '^([0-9a-f]{64})  (.+)$') {
        throw "Linha invalida em SHA256SUMS.txt: $line"
    }
    $actual = Get-Sha256Hex (Join-Path $verifyDir $Matches[2])
    if ($actual -ne $Matches[1]) {
        throw "Hash divergente em SHA256SUMS.txt para $($Matches[2])"
    }
}

$env:STREAM_SECONDS = '2'
if (Test-Path -LiteralPath "$sdk/bin") {
    $env:Path = "$([IO.Path]::GetFullPath("$sdk/bin"));$env:Path"
}
& "$verifyDir/stream.exe" check
if ($LASTEXITCODE -ne 0) {
    throw 'Erro no smoke test.'
}
