# Windows PowerShell 5.1 x64. No registry changes or system-wide PATH edits.
[CmdletBinding()]
param([ValidateSet('Menu','Tudo','Video','Monitor','Audio','Camera','Xbox','Verificar','Cache','Inventario','Abertos','Fechar')][string]$Acao='Menu',
      [string]$Cache='',
      # Modo usado pelo instalador: pasta do Stream, arquivo de saida e sem perguntas.
      [string]$Destino='',
      [string]$Saida='',
      [switch]$Instalador,
      # Com Abertos/Fechar: inclui copias portateis abertas em outras pastas.
      [switch]$Portatil)
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
# Aberto a partir de um PowerShell 7, o 5.1 herda modulos que nao carregam.
if($PSVersionTable.PSEdition -ne 'Core'){$env:PSModulePath="$env:ProgramFiles\WindowsPowerShell\Modules;$PSHOME\Modules"}
$ScriptDir = if ($PSScriptRoot) { $PSScriptRoot } else { Split-Path -Parent $MyInvocation.MyCommand.Path }
if (!$Cache) { $Cache = Join-Path $ScriptDir 'downloads' }
# Tabela unica de downloads, usada tambem pelo instalador (Stream.iss).
$packages = @{}
foreach($line in [IO.File]::ReadAllLines((Join-Path $ScriptDir 'pacotes.txt'))){
    if(!$line.Trim()){continue}
    $name,$url,$digest=$line.Trim().Split('|')
    $packages[$name]=@($url,$digest)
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
function Invoke-Setup([string]$File,[string]$Arguments='',[int[]]$Aceitos=@()){
    Assert-Signature $File
    $options=@{FilePath=$File;WorkingDirectory=(Split-Path -Parent $File);Verb='RunAs';Wait=$true;PassThru=$true}
    if($Arguments){$options.ArgumentList=$Arguments}
    $process=Start-Process @options
    if($process.ExitCode -in 3010,1641){Write-Host 'Reinicio necessario.';$script:reinicio=$true}
    elseif($process.ExitCode -ne 0 -and $process.ExitCode -notin $Aceitos){throw "Instalador retornou $($process.ExitCode) em $File"}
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
        Video=(!@($required | Where-Object {!(Test-Path -LiteralPath (Join-Path $native $_))}).Count) -and
            (Test-Path -LiteralPath (Join-Path $native 'ffmpeg.sha256')) -and
            ((Get-Content -LiteralPath (Join-Path $native 'ffmpeg.sha256') -TotalCount 1) -eq $packages['ffmpeg.zip'][1])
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
                [IO.Directory]::CreateDirectory($native) | Out-Null
                foreach($item in $required){
                    $file=Join-Path $bin $item
                    $dest=Join-Path $native $item
                    if(!$Instalador -and (Test-Path -LiteralPath $dest) -and (Get-Sha256Hex $dest) -ne (Get-Sha256Hex $file)){
                        throw "Versao diferente em $dest. Abra o instalador do Stream de novo."
                    }
                    if($Instalador -or !(Test-Path -LiteralPath $dest)){Copy-Item -LiteralPath $file -Destination $dest -Force}
                }
                # Gravado so depois de copiar tudo: sem ele, o instalador baixa e copia de novo.
                Set-Content -LiteralPath (Join-Path $native 'ffmpeg.sha256') -Value $packages['ffmpeg.zip'][1] -Encoding Ascii
            }
            'Monitor' {
                Expand-Archive -LiteralPath (Get-PackageFile 'vdd.zip') -DestinationPath "$work\display"
                Assert-Signature "$work\display\MttVDD.cat"
                $pnp="$env:SystemRoot\System32\pnputil.exe"
                # 259 = pacote adicionado, ainda sem dispositivo.
                Invoke-Setup $pnp ('/add-driver "'+$work+'\display\MttVDD.inf" /install') 259
                if(!(Get-Inventory).MonitorRegistrado){
                    Expand-Archive -LiteralPath (Get-PackageFile 'nefcon.zip') -DestinationPath "$work\tools"
                    Invoke-Setup "$work\tools\x64\nefconc.exe" ('install "'+$work+'\display\MttVDD.inf" Root\MttVDD --no-duplicates')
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
                Invoke-Setup "$work\OBS-Studio-33.0.3-Windows-x64-Installer.exe" $(if($Instalador){'/S'})
            }
            'Xbox' {
                Write-Host 'ViGEmBus 1.22 e legado. Use somente para controles virtuais.'
                Copy-Item -LiteralPath (Get-PackageFile 'vigem.exe') -Destination "$work\ViGEmBus_1.22.0_x64_x86_arm64.exe"
                Invoke-Setup "$work\ViGEmBus_1.22.0_x64_x86_arm64.exe" $(if($Instalador){'/exenoui /qn /norestart'})
            }
        }
    } finally {Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue}
}
if($Acao -in 'Abertos','Fechar'){
    # Abertos sai com 10 quando ha um Stream desta pasta em execucao.
    if(!$Destino){$Destino=$ScriptDir}
    $names='launcher.exe','stream.exe','capture.exe','scene.exe','ffmpeg.exe','ffplay.exe','ffprobe.exe'
    $folders=@($Destino)
    if($Portatil){
        $folders+=@(Get-CimInstance Win32_Process -Filter "Name='launcher.exe'" | Where-Object ExecutablePath |
            ForEach-Object {Split-Path -Parent $_.ExecutablePath} |
            Where-Object {Test-Path -LiteralPath (Join-Path $_ 'Iniciar.cmd')})
    }
    function Get-StreamProcess {
        Get-CimInstance Win32_Process | Where-Object {$_.ExecutablePath -and $_.Name -in $names} | Where-Object {
            $path=$_.ExecutablePath
            @($folders | Where-Object {$path.StartsWith($_.TrimEnd('\')+'\',[StringComparison]::OrdinalIgnoreCase)}).Count
        }
    }
    $open=@(Get-StreamProcess)
    if($Acao -eq 'Abertos'){if($open.Count){exit 10};exit 0}
    # Primeiro o painel e o host: os auxiliares veem o canal fechar e devolvem som e telas.
    $open | Where-Object {$_.Name -in 'launcher.exe','stream.exe' -and $_.CommandLine -notmatch '-worker'} |
        ForEach-Object {Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue}
    Start-Sleep -Seconds 5
    Get-StreamProcess | ForEach-Object {Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue}
    Start-Sleep -Seconds 1
    if(@(Get-StreamProcess).Count){exit 1}
    exit 0
}
[Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12
if($Acao -eq 'Cache'){
    foreach($name in $packages.Keys){Get-PackageFile $name | Out-Null}
    return
}
if($env:OS -ne 'Windows_NT' -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64'){throw 'Use Windows x64 e PowerShell de 64 bits.'}
if(!$Destino){$Destino=$ScriptDir}
$native=Join-Path $Destino 'native'
$required=@('ffmpeg.exe','ffprobe.exe','ffplay.exe','avdevice-63.dll','avfilter-12.dll','avcodec-63.dll','avformat-63.dll','avutil-61.dll','swresample-7.dll','swscale-10.dll')
if($Acao -eq 'Inventario'){
    $state=Get-Inventory
    $lines=foreach($item in $state.PSObject.Properties){"$($item.Name)=$([int][bool]$item.Value)"}
    [IO.File]::WriteAllLines($Saida,[string[]]$lines)
    return
}
if($Instalador){
    # Codigos de saida: 0 pronto, 3010 reiniciar, 2 nao confirmado, 1 falha.
    if($Saida){Start-Transcript -Path $Saida -Append | Out-Null}
    $code=1
    try {
        Install-Component $Acao
        $detected=$false
        foreach($try in 1..5){
            if((Get-Inventory).$Acao){$detected=$true;break}
            Start-Sleep -Seconds 2
        }
        # O VB-CABLE so fica pronto depois de reiniciar.
        $code=if($reinicio -or ($detected -and $Acao -eq 'Audio')){3010}elseif($detected){0}else{2}
    } catch {Write-Warning "$Acao - $_"}
    if($Saida){Stop-Transcript | Out-Null}
    exit $code
}
if(!(Test-Path -LiteralPath "$native\capture.exe")){throw 'Instalacao incompleta. Execute o instalador do Stream de novo.'}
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
