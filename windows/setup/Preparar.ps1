# Windows PowerShell 5.1 x64. No registry changes or system-wide PATH edits.
[CmdletBinding()]
param([ValidateSet('Menu','Tudo','Video','Monitor','Audio','Camera','Xbox','Verificar','Cache')][string]$Acao='Menu',
      [string]$Cache='')
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
$ScriptDir = if ($PSScriptRoot) { $PSScriptRoot } else { Split-Path -Parent $MyInvocation.MyCommand.Path }
if (!$Cache) { $Cache = Join-Path $ScriptDir 'downloads' }
$packages = @{
    'ffmpeg.zip'=@('https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-full_build-shared.zip','d010a19b78d5eae62dca8d4c7f195acd56dae8ed6fb85f72821edd9437da2898')
    'vdd.zip'=@('https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/download/26.12.3/VirtualDisplayDriver-x64.Driver.Only.zip','9238068c6288e05445381e7bfb111d71e1a554d44f5f9293d5156d181c83c066')
    'nefcon.zip'=@('https://github.com/nefarius/nefcon/releases/download/v1.21.1/nefcon_v1.21.1.zip','28292f4b1417484db6ad23c47ffc18ea99d3de3bdb3bbbe60c8ed11703a3780a')
    'cable.zip'=@('https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip','bc44e8974191a5a2427d6c979e2dab08dbb09925f3f435dfa2f0ba3e45b6eb90')
    'obs.exe'=@('https://github.com/obsproject/obs-studio/releases/download/33.0.3/OBS-Studio-33.0.3-Windows-x64-Installer.exe','700be33c01468c2a1e43820bbcc49ba914f570f0f82250022bb680fba43b2a67')
    'vigem.exe'=@('https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe','89220a7865076b342892f98865f3499fb7c4cfd673159e89d352c360fd014c6a')
}
function Get-Sha256Hex([string]$Path){
    $full=(Resolve-Path -LiteralPath $Path).ProviderPath
    $sha=[System.Security.Cryptography.SHA256]::Create()
    $stream=$null
    try {
        $stream=[System.IO.File]::OpenRead($full)
        $bytes=$sha.ComputeHash($stream)
        return ([System.BitConverter]::ToString($bytes)).Replace('-','').ToLowerInvariant()
    } finally {
        if($null -ne $stream){$stream.Dispose()}
        if($null -ne $sha){$sha.Dispose()}
    }
}
function Get-PackageFile([string]$Name){
    $url,$digest=$packages[$Name]
    if(!$digest){throw "Pacote desconhecido $Name"}
    $path=Join-Path $Cache $Name
    if(!(Test-Path -LiteralPath $path)){
        Write-Host "Baixando $Name de $url"
        [IO.Directory]::CreateDirectory($Cache) | Out-Null
        $part="$path.$([guid]::NewGuid()).part"
        try {
            Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $part
            if((Get-Sha256Hex $part) -ne $digest){throw "SHA-256 divergente em $Name"}
            Move-Item -LiteralPath $part -Destination $path
        } finally { if(Test-Path -LiteralPath $part){Remove-Item -LiteralPath $part} }
    }
    if((Get-Sha256Hex $path) -ne $digest){throw "SHA-256 divergente. Remova apenas $path e tente novamente."}
    Write-Host "SHA-256 OK  $Name"
    return $path
}
function Assert-Signature([string]$Path){
    if(!(Get-Command Get-AuthenticodeSignature -ErrorAction SilentlyContinue) -and $PSVersionTable.PSEdition -ne 'Core'){
        Import-Module (Join-Path $PSHOME 'Modules\Microsoft.PowerShell.Security\Microsoft.PowerShell.Security.psd1') -ErrorAction Stop
    }
    $sig=Get-AuthenticodeSignature -LiteralPath $Path
    if($sig.Status -ne 'Valid'){throw "Assinatura nao validada em $Path ($($sig.Status))"}
    Write-Host "Assinado por $($sig.SignerCertificate.Subject)"
}
function Invoke-Setup([string]$File,[string]$Arguments=''){
    Assert-Signature $File
    $options=@{FilePath=$File;WorkingDirectory=(Split-Path -Parent $File);Verb='RunAs';Wait=$true;PassThru=$true}
    if($Arguments){$options.ArgumentList=$Arguments}
    $process=Start-Process @options
    if($process.ExitCode -eq 3010){Write-Host 'Reinicio necessario.'}
    elseif($process.ExitCode -ne 0){throw "Instalador retornou $($process.ExitCode) em $File"}
}
function Get-Inventory {
    $devices=@(Get-PnpDevice -PresentOnly -ErrorAction Stop)
    $video='Registry::HKEY_CLASSES_ROOT\CLSID\{860BB310-5D01-11D0-BD3B-00A0C911CE86}\Instance'
    $camera=Test-Path -LiteralPath $video
    if($camera){$camera=[bool](Get-ChildItem -LiteralPath $video | Where-Object {$_.GetValue('FriendlyName') -eq 'OBS Virtual Camera'})}
    $mttvdd=@($devices | Where-Object {$_.HardwareID -contains 'Root\MttVDD' -or $_.HardwareID -contains 'MttVDD'})
    $monitor=@($devices | Where-Object {
        $_.HardwareID -contains 'Root\MttVDD' -or
        $_.HardwareID -contains 'MttVDD' -or
        $_.HardwareID -contains 'root\sudomaker\sudovda' -or
        ($_.Class -eq 'Display' -and $_.FriendlyName -match 'SudoMaker Virtual Display')
    })
    $audio=@($devices | Where-Object {$_.Class -eq 'AudioEndpoint' -and $_.Status -eq 'OK' -and $_.FriendlyName -match 'VB-Audio Virtual Cable|CABLE (Input|Output)'})
    $bus=@($devices | Where-Object {$_.FriendlyName -match 'ViGEm|Virtual Gamepad Emulation'})
    [pscustomobject]@{
        Video=!( @($required | Where-Object {!(Test-Path -LiteralPath (Join-Path $native $_))}).Count )
        Monitor=[bool]($monitor | Where-Object Status -eq 'OK')
        MonitorRegistrado=($mttvdd.Count -gt 0)
        Audio=([bool]($audio | Where-Object InstanceId -match 'MMDEVAPI\\\{0\.0\.0\.') -and [bool]($audio | Where-Object InstanceId -match 'MMDEVAPI\\\{0\.0\.1\.'))
        Camera=$camera
        Xbox=[bool]($bus | Where-Object Status -eq 'OK')
    }
}
function Install-Component([string]$Name){
    $state=Get-Inventory
    if($state.$Name -and $Name -ne 'Video'){Write-Host "$Name ja detectado.";return}
    $work=Join-Path ([IO.Path]::GetTempPath()) ("Stream-"+[guid]::NewGuid())
    [IO.Directory]::CreateDirectory($work) | Out-Null
    try {
        switch($Name){
            'Video' {
                Expand-Archive -LiteralPath (Get-PackageFile 'ffmpeg.zip') -DestinationPath $work
                $bin=Join-Path $work 'ffmpeg-9.1-full_build-shared\bin'
                foreach($item in $required){
                    $file=Join-Path $bin $item
                    if(!(Test-Path -LiteralPath $file)){throw "Ausente $item"}
                }
                foreach($item in $required){
                    $file=Join-Path $bin $item
                    $dest=Join-Path $native $item
                    if((Test-Path -LiteralPath $dest) -and (Get-Sha256Hex $dest) -ne (Get-Sha256Hex $file)){
                        throw "Versao diferente em $dest. Extraia o Stream em uma nova pasta."
                    }
                    if(!(Test-Path -LiteralPath $dest)){Copy-Item -LiteralPath $file -Destination $dest}
                }
            }
            'Monitor' {
                Expand-Archive -LiteralPath (Get-PackageFile 'vdd.zip') -DestinationPath "$work\display"
                Assert-Signature "$work\display\MttVDD.cat"
                $pnp="$env:SystemRoot\System32\pnputil.exe"
                Invoke-Setup $pnp ('/add-driver "'+$work+'\display\MttVDD.inf" /install')
                if(!(Get-Inventory).MonitorRegistrado){
                    Expand-Archive -LiteralPath (Get-PackageFile 'nefcon.zip') -DestinationPath "$work\tools"
                    Invoke-Setup "$work\tools\x64\nefconc.exe" '--create-device-node --hardware-id Root\MttVDD --class-name Display --class-guid 4D36E968-E325-11CE-BFC1-08002BE10318 --no-duplicates'
                }
                Write-Host 'No Windows, use Estender estes videos. Nao desative a tela fisica.'
            }
            'Audio' {
                Expand-Archive -LiteralPath (Get-PackageFile 'cable.zip') -DestinationPath "$work\cable"
                Assert-Signature "$work\cable\vbaudio_cable64_win10.cat"
                Write-Host 'Selecione Install Driver no VB-CABLE. Reinicie depois de concluir.'
                Invoke-Setup "$work\cable\VBCABLE_Setup_x64.exe"
            }
            'Camera' {
                Write-Host 'Instale o OBS com Virtual Camera. Nao inicie a camera pelo OBS.'
                Copy-Item -LiteralPath (Get-PackageFile 'obs.exe') -Destination "$work\OBS-Studio-33.0.3-Windows-x64-Installer.exe"
                Invoke-Setup "$work\OBS-Studio-33.0.3-Windows-x64-Installer.exe"
            }
            'Xbox' {
                Write-Host 'ViGEmBus 1.22 e legado. Use somente para controles virtuais.'
                Copy-Item -LiteralPath (Get-PackageFile 'vigem.exe') -Destination "$work\ViGEmBus_1.22.0_x64_x86_arm64.exe"
                Invoke-Setup "$work\ViGEmBus_1.22.0_x64_x86_arm64.exe"
            }
        }
    } finally {Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue}
}
[Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12
if($Acao -eq 'Cache'){
    foreach($name in $packages.Keys){Get-PackageFile $name | Out-Null}
    return
}
if($env:OS -ne 'Windows_NT' -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64'){throw 'Use Windows x64 e PowerShell de 64 bits.'}
$native=Join-Path $PSScriptRoot 'native'
$required=@('ffmpeg.exe','ffprobe.exe','ffplay.exe','avdevice-63.dll','avfilter-12.dll','avcodec-63.dll','avformat-63.dll','avutil-61.dll','swresample-7.dll','swscale-10.dll')
if(!(Test-Path -LiteralPath "$native\capture.exe")){throw 'Extraia todo o ZIP antes de continuar.'}
if($Acao -eq 'Menu'){
    Get-Inventory | Format-List
    Write-Host '1 Preparar tudo   2 FFmpeg   3 Monitor virtual   4 VB-CABLE   5 OBS Camera   6 Xbox   7 Verificar   0 Sair'
    $choice=Read-Host 'Opcao'
    if($choice -notmatch '^[1-7]$'){return}
    $Acao=@('Menu','Tudo','Video','Monitor','Audio','Camera','Xbox','Verificar')[[int]$choice]
}
$failures=@()
$tasks=if($Acao -eq 'Tudo'){'Video','Monitor','Audio','Camera','Xbox'}elseif($Acao -ne 'Verificar'){$Acao}
foreach($component in $tasks){
    try {Install-Component $component}
    catch {Write-Warning "$component - $_";$failures+=$component}
}
Start-Sleep -Seconds 2
$state=Get-Inventory
$state | Format-List
if($state.Video){
    $env:Path="$native;$env:Path"
    & "$PSScriptRoot\stream.exe" displays
    if($LASTEXITCODE -ne 0){$failures+='DXGI'}
    & "$PSScriptRoot\stream.exe" check
    if($LASTEXITCODE -ne 0){$failures+='Teste local'}
}
foreach($component in $tasks){if(!$state.$component){$failures+=$component}}
if($failures.Count){throw "Pendencias: $($failures -join ', '). Reinicie se solicitado e verifique de novo."}
Write-Host 'True indica deteccao local. Confira a sessao real seguindo CONTINUAR.md.'
