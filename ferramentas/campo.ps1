# PowerShell 7. Run from the extracted package. No discovery or firewall changes.
param(
    [Parameter(Mandatory)][ValidateSet('host','client')][string]$Side,
    [Parameter(Mandatory)][string]$Endpoint,
    [ValidateRange(5,86400)][int]$Seconds=1800,
    [ValidateSet('demo','window','desktop')][string]$Source='demo',
    [uint64]$WindowId=0,
    [ValidatePattern('^[a-f0-9]{64}$')][string]$DisplayKey,
    [ValidateSet('rtp','raw','reliable')][string]$Transport='rtp',
    [ValidateRange(0,200000)][int]$MaxKbps=0,
    [switch]$Audio,
    [switch]$Overlay
)
$ErrorActionPreference='Stop'
$address=[Net.IPEndPoint]::Parse($Endpoint)
if(!$address.Port -or $address.Address.Equals([Net.IPAddress]::Any) -or $address.Address.Equals([Net.IPAddress]::IPv6Any)){throw 'Use o endereço da interface LAN com porta fixa.'}
if($Source -eq 'window' -and $Side -eq 'host' -and !$WindowId){throw 'Informe WindowId para compartilhar a janela.'}
if($Source -eq 'demo' -and $Transport -eq 'raw'){throw 'A fonte demo usa rtp ou reliable.'}
if($Source -eq 'demo' -and $Seconds -gt 3600){throw 'Para mais de uma hora use uma janela ou desktop.'}
if($MaxKbps -and $MaxKbps -lt 500){throw 'Limite de rede inválido.'}
if($DisplayKey -and ($Side -ne 'host' -or $Source -ne 'desktop')){throw 'DisplayKey requer host e desktop.'}
$exe=(Resolve-Path ./stream.exe).Path
$out=New-Item -ItemType Directory -Path ("field-"+$Side+"-"+(Get-Date -Format 'yyyyMMdd-HHmmss'))
$before=@{}
foreach($item in Get-ChildItem Env:STREAM_*){$before[$item.Name]=$item.Value}
try{
    foreach($key in $before.Keys){[Environment]::SetEnvironmentVariable($key,$null)}
    $env:STREAM_REPORT_DIR=$out.FullName
    $env:STREAM_SECONDS="$Seconds"
    $env:STREAM_LIMIT="$Seconds"
    $env:STREAM_RELIABLE=[int]($Transport -ne 'rtp')
    $env:STREAM_RTP=[int]($Transport -eq 'rtp')
    $env:STREAM_RAW=[int]($Transport -eq 'raw')
    if($Transport -eq 'raw' -and $Side -eq 'host'){
        $env:STREAM_NV12='1'
        $env:STREAM_ADAPT='1'
    }
    $env:STREAM_NATIVE='1'
    $env:STREAM_METRICS='1'
    $env:STREAM_OVERLAY=[int]$Overlay.IsPresent
    $env:STREAM_WAIT_VIDEO='1'
    $env:STREAM_FEC='auto'
    $env:STREAM_MAX_KBPS="$MaxKbps"
    if($Audio){
        if($Side -eq 'client'){$env:STREAM_LISTEN='1'}
        elseif($Source -ne 'demo'){$env:STREAM_LOOPBACK='1'}
    }
    if($DisplayKey){$env:STREAM_DISPLAY_KEY=$DisplayKey.ToLowerInvariant()}
    if($WindowId){$env:STREAM_HWND="$WindowId"}
    $clock=[Diagnostics.Stopwatch]::StartNew()
    # Invitation is confined to the console and is never redirected into this report.
    if($Side -eq 'host'){
        & $exe host $Source $Endpoint 2> "$out/host.log"
    }else{
        Write-Host 'Cole o convite privado no terminal e pressione Enter.'
        & $exe play $Endpoint 2> "$out/player.log" > "$out/stats.json"
    }
    $code=$LASTEXITCODE
    $clock.Stop()
    if($Side -eq 'host' -and $Transport -eq 'raw'){
        $events=@(foreach($line in [IO.File]::ReadLines("$out/host.log")){
            if($line -match '^capture_ready=(\d+) frame=(\d+) gap_ms=([\d.]+) input=(\d+x\d+) output=(\d+x\d+)$'){
                [ordered]@{generation=[int]$Matches[1];frame=[int]$Matches[2]
                    gap_ms=[double]::Parse($Matches[3],[Globalization.CultureInfo]::InvariantCulture)
                    input=$Matches[4];output=$Matches[5]}
            }
        })
        ConvertTo-Json -InputObject $events | Set-Content "$out/capture.json"
    }
    [ordered]@{
        side=$Side;requested=$Seconds;elapsed=$clock.Elapsed.TotalSeconds
        source=$Source;transport=$Transport;budget_kbps=$MaxKbps;audio=$Audio.IsPresent;exit=$code;binary=(Get-FileHash $exe).Hash
        system=[Environment]::OSVersion.VersionString
    }|ConvertTo-Json|Set-Content "$out/run.json"
    if($code){throw "Falha $code. Consulte $out."}
}finally{
    foreach($item in Get-ChildItem Env:STREAM_*){[Environment]::SetEnvironmentVariable($item.Name,$null)}
    foreach($key in $before.Keys){[Environment]::SetEnvironmentVariable($key,$before[$key])}
}
