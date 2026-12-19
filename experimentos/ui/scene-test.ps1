# Requires PowerShell 7. No capture of a user window. The invitation stays in memory.
param([switch]$AsyncEncoder)
$ErrorActionPreference='Stop'
Push-Location $PSScriptRoot
$key=[guid]::NewGuid().ToString('N')
$jobs=[Collections.Generic.List[Diagnostics.Process]]::new()
function Start-SceneComponent([string]$name,[string[]]$parameters,[hashtable]$values){
    $info=[Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $name).Path)
    $info.UseShellExecute=$false
    $info.CreateNoWindow=$true
    $info.RedirectStandardOutput=$true
    $info.RedirectStandardInput=$true
    $info.RedirectStandardError=$true
    foreach($arg in $parameters){$info.ArgumentList.Add($arg)}
    foreach($k in @($info.Environment.Keys)){
        if($k -like 'STREAM_*' -or $k -like 'AB_*'){$info.Environment.Remove($k)|Out-Null}
    }
    foreach($k in $values.Keys){$info.Environment[$k]=[string]$values[$k]}
    $proc=[Diagnostics.Process]::Start($info)
    $jobs.Add($proc)
    $proc.BeginErrorReadLine()
    return $proc
}
function Read-SceneLine([Diagnostics.Process]$proc){
    $line=$proc.StandardOutput.ReadLineAsync()
    if(!$line.Wait(12000) -or !$line.Result){throw 'Sem resposta do componente'}
    return $line.Result
}
try{
    $scene=Start-SceneComponent 'native/scene.exe' @() @{STREAM_ENGINE_KEY=$key;SCENE_LEAD=11;STREAM_ASYNC_NVENC=[int]$AsyncEncoder.IsPresent}
    $win=Read-SceneLine $scene
    if($win -notmatch '^[0-9]+$'){throw 'HWND inválido'}
    $server=Start-SceneComponent 'stream.exe' @('host','window','127.0.0.1:0') @{
        STREAM_RAW=1;STREAM_RELIABLE=1;STREAM_HWND=$win;STREAM_ENGINE_KEY=$key
        STREAM_ENCODER='h264_nvenc';STREAM_KBPS=6000;STREAM_FPS=60;STREAM_LIMIT=10
    }
    $endpoint=Read-SceneLine $server
    if($endpoint -notmatch '^Host (127\.0\.0\.1:\d+) '){throw 'Host não iniciado'}
    $ip=$Matches[1]
    $player=Start-SceneComponent 'stream.exe' @('play',$ip) @{STREAM_NATIVE=1;STREAM_WAIT_VIDEO=1}
    $player.StandardInput.WriteLine((Read-SceneLine $server))
    $player.StandardInput.Close()
    foreach($p in $player,$server){
        if(!$p.WaitForExit(25000) -or $p.ExitCode){throw 'Falha na sessão'}
    }
    $stats=$player.StandardOutput.ReadToEnd()|ConvertFrom-Json
    if($stats.delivered -lt 1 -or $stats.lost){throw 'Transmissão incompleta'}
    $stats
}finally{
    Pop-Location
    foreach($proc in $jobs){
        if(!$proc.HasExited){$proc.Kill($true);$proc.WaitForExit()}
        $proc.Dispose()
    }
}



