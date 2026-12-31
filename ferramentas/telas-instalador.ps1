# Usado pelo CI: abre o instalador e fotografa as primeiras telas, sem chegar a instalar.
param([string]$Prefixo, [string[]]$Telas)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
New-Item -ItemType Directory -Force runs/telas | Out-Null
$shell = New-Object -ComObject WScript.Shell
Start-Process dist/local/Stream-Setup-x64.exe
Start-Sleep -Seconds 8
foreach ($tela in $Telas) {
    $window = Get-Process | Where-Object { $_.ProcessName -like 'Stream-Setup*' -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    if ($window) { $shell.AppActivate($window.Id) | Out-Null }
    Start-Sleep -Seconds 2
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    $graphics = [System.Drawing.Graphics]::FromImage($image)
    $graphics.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $image.Save("$PWD/runs/telas/$Prefixo-$tela.png")
    $graphics.Dispose(); $image.Dispose()
    if ($tela -ne $Telas[-1]) {
        $shell.SendKeys('{ENTER}')
        Start-Sleep -Seconds 15
    }
}
Get-Process | Where-Object ProcessName -like 'Stream-Setup*' | Stop-Process -Force
