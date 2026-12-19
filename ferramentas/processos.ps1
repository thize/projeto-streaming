param([string]$Bin = "target/release/stream.exe",[switch]$Janela)
$ErrorActionPreference="Stop"
Set-Location "$PSScriptRoot/.."
function New-StreamProcess([string]$Arguments) {
    $i=[System.Diagnostics.ProcessStartInfo]::new()
    $i.FileName=(Resolve-Path $Bin).Path
    $i.Arguments=$Arguments
    $i.UseShellExecute=$false
    $i.CreateNoWindow=$true
    $i.RedirectStandardInput=$true
    $i.RedirectStandardOutput=$true
    $i.EnvironmentVariables["STREAM_SECONDS"]=if ($Janela) {"4"} else {"2"}
    $i.EnvironmentVariables["SDL_AUDIODRIVER"]="dummy"
    foreach ($flag in "STREAM_MIC","STREAM_LISTEN","STREAM_PAD","STREAM_HW","STREAM_FEC") {$i.EnvironmentVariables[$flag]="0"}
    $i.EnvironmentVariables["STREAM_ENCODER"]="libx264"
    $i.EnvironmentVariables["STREAM_DROP"]="0"
    return [Diagnostics.Process]::Start($i)
}
$server=New-StreamProcess "host demo 127.0.0.1:0"
$client=$null
try {
    $hello=$server.StandardOutput.ReadLineAsync().WaitAsync([TimeSpan]::FromSeconds(10)).GetAwaiter().GetResult()
    if ($hello -notmatch '^Host (127\.0\.0\.1:\d+) ') {throw "Host indisponível"}
    $addr=$Matches[1]
    $invite=$server.StandardOutput.ReadLine()
    $action=if ($Janela) {"play"} else {"verify"}
    $client=New-StreamProcess "$action $addr"
    $client.StandardInput.WriteLine($invite)
    $client.StandardInput.Close()
    if (!$client.WaitForExit(25000) -or $client.ExitCode -ne 0) {throw "Erro no consumidor"}
    if (!$server.WaitForExit(10000) -or $server.ExitCode -ne 0) {throw "Erro no host"}
    $stats=$client.StandardOutput.ReadToEnd() | ConvertFrom-Json
    if ($stats.lost -ne 0 -or $stats.bytes -lt 1) {throw "Transferência incompleta"}
    New-Item -ItemType Directory -Force runs | Out-Null
    $name=if ($Janela) {"janela"} else {"processos"}
    $stats | ConvertTo-Json | Set-Content "runs/$name.json"
    $stats
} finally {
    foreach ($process in @($server,$client)) {
        if ($null -ne $process) {
            if (!$process.HasExited) {$process.Kill($true)}
            $process.Dispose()
        }
    }
}
