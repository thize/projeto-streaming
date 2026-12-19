# Read-only report. No installation, device enablement, microphone capture or changes to defaults.
param([string]$Package,[string]$ExpectedSha256)
$ErrorActionPreference='Stop'
$summary=[ordered]@{input='keyboard-mouse';controller='not detected';audio='not detected';package='not supplied'}
if($Package){
    if($ExpectedSha256 -notmatch '^[0-9a-fA-F]{64}$'){throw 'Forneça o SHA-256 verificado do fabricante.'}
    $file=(Get-Item -LiteralPath $Package)
    if($file.PSIsContainer -or $file.Extension -notin '.exe','.msi','.cat'){throw 'Tipo de pacote inválido'}
    $hash=(Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
    if($hash -ne $ExpectedSha256){throw 'Hash divergente'}
    $signature=Get-AuthenticodeSignature -LiteralPath $file.FullName
    if($signature.Status -ne 'Valid'){throw 'Assinatura inválida'}
    $summary.package='verified'
    $summary.signer=$signature.SignerCertificate.Subject
}
try{
    $devices=Get-PnpDevice -PresentOnly -ErrorAction Stop | Where-Object Status -eq 'OK'
    if($devices | Where-Object FriendlyName -Match 'ViGEm|Virtual Gamepad Emulation'){$summary.controller='bus present'}
    if($devices | Where-Object { $_.Class -eq 'AudioEndpoint' -and $_.FriendlyName -match 'CABLE|Voicemeeter' }){$summary.audio='virtual endpoint present'}
}catch{
    $summary.controller='inventory unavailable'
    $summary.audio='inventory unavailable'
}
$summary | ConvertTo-Json
