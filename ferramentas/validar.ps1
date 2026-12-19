param([string]$Bin = "target/release/stream.exe")
$ErrorActionPreference = "Stop"
Set-Location "$PSScriptRoot/.."
if (!(Test-Path $Bin)) { throw "Compile o executável antes de validar." }
New-Item -ItemType Directory -Force runs | Out-Null
$env:STREAM_SECONDS="3"
$env:STREAM_ENCODER="libx264"
$env:STREAM_FPS="60"
$env:STREAM_KBPS="6000"
# Som e vídeo gerados localmente. Nenhuma entrada física.
function Get-FixtureFrames {
    $lines = ffmpeg -nostdin -hide_banner -v error -f lavfi -i "testsrc2=size=640x360:rate=60" -frames:v 120 -f framemd5 -
    if ($LASTEXITCODE -ne 0) { throw "Erro ao gerar cena" }
    return @($lines | Where-Object { $_ -notmatch "^#" })
}
function Test-Frames($a,$b) {
    if ($a.Count -ne 120 -or $b.Count -ne 120) {return $false}
    return ($a -join "|") -eq ($b -join "|")
}
$a=Get-FixtureFrames
$b=Get-FixtureFrames
if (!(Test-Frames $a $b) -or (Test-Frames $a $b[1..119])) {throw "Cena inconsistente"}
$a | Set-Content runs/scene.txt
$reports=foreach ($mode in "limpo","rtx","hibrido") {
    $env:STREAM_DROP=if ($mode -eq "limpo") {"0"} else {"1"}
    $env:STREAM_FEC=if ($mode -eq "hibrido") {"1"} else {"0"}
    $line = & $Bin check
    if ($LASTEXITCODE -ne 0) {throw "Falha no modo $mode"}
    $r=$line | ConvertFrom-Json
    if ($r.lost -ne 0 -or $r.delivered -lt 100 -or ($mode -eq "rtx" -and $r.nacks -lt 1) -or ($mode -eq "hibrido" -and $r.recovered -lt 1)) {throw "Recuperação inválida em $mode"}
    $r | Add-Member -PassThru -NotePropertyName mode -NotePropertyValue $mode
}
$reports | Export-Csv runs/loopback.csv
$reports | ConvertTo-Json | Set-Content runs/loopback.json
& $Bin lab > runs/simulacao.json
if ($LASTEXITCODE -ne 0) {throw "Falha no laboratório"}
& $Bin probe > runs/encoders.json
if ($LASTEXITCODE -ne 0) {throw "Falha na sondagem"}
$hash=(Get-FileHash $Bin -Algorithm SHA256).Hash
@{sha256=$hash;rust=(rustc -V);ffmpeg=(ffmpeg -version | Select-Object -First 1);platform=[System.Environment]::OSVersion.VersionString} | ConvertTo-Json | Set-Content runs/build.json
cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc --all-features | ConvertFrom-Json | Select-Object -ExpandProperty packages | Select-Object name,version,license | Export-Csv runs/deps.csv
if ($LASTEXITCODE -ne 0) {throw "Falha ao inventariar dependências"}
$reports | Format-Table

