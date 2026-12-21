# Windows PowerShell 5.1+ x64 atomic updater and rollback script.
[CmdletBinding()]
param(
    [string]$InstallDir = $PSScriptRoot,
    [string]$UpdateDir = '',
    [string]$Channel = '',
    [string]$PublicKey = '',
    [int]$CurrentBuild = -1,
    [string]$ArchiveName = 'Stream-Windows-x64.zip',
    [string]$RollbackDir = '',
    [string]$Restore = '',
    [switch]$SimulateSwapFailure
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

function Get-Sha256Hex {
    param([Parameter(Mandatory = $true)][string]$Path)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $stream = [System.IO.File]::OpenRead($Path)
    try {
        $bytes = $sha.ComputeHash($stream)
        return ([System.BitConverter]::ToString($bytes)).Replace('-', '').ToLowerInvariant()
    } finally {
        $stream.Dispose()
        $sha.Dispose()
    }
}

function Assert-NotReparsePoint {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [switch]$MustExist,
        [switch]$MustBeDir,
        [switch]$MustBeFile
    )
    $item = Get-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
    if (-not $item) {
        if ($MustExist) { throw "Caminho ausente: $Path" }
        return
    }
    if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw "Link simbolico ou reparse point recusado: $Path"
    }
    if ($MustBeDir -and -not $item.PSIsContainer) {
        throw "Pasta esperada em: $Path"
    }
    if ($MustBeFile -and $item.PSIsContainer) {
        throw "Arquivo regular esperado em: $Path"
    }
}

function Assert-SafeRelativePath {
    param(
        [Parameter(Mandatory = $true)][string]$BaseDir,
        [Parameter(Mandatory = $true)][string]$RelPath
    )
    if ([string]::IsNullOrWhiteSpace($RelPath)) {
        throw 'Caminho relativo vazio.'
    }
    if ([IO.Path]::IsPathRooted($RelPath)) {
        throw "Caminho absoluto recusado: $RelPath"
    }
    $normalized = $RelPath -replace '/', '\'
    foreach ($segment in ($normalized -split '\\')) {
        if ($segment -eq '..' -or $segment -eq '.') {
            throw "Segmento de caminho invalido: $RelPath"
        }
    }
    $baseFull = [IO.Path]::GetFullPath($BaseDir).TrimEnd('\') + '\'
    $targetFull = [IO.Path]::GetFullPath((Join-Path $BaseDir $normalized))
    if (-not $targetFull.StartsWith($baseFull, [StringComparison]::OrdinalIgnoreCase)) {
        throw "Caminho escapa da pasta base: $RelPath"
    }
    return $targetFull
}

function Assert-MZHeader {
    param([Parameter(Mandatory = $true)][string]$FilePath)
    $fs = [IO.File]::OpenRead($FilePath)
    try {
        $buf = New-Object byte[] 2
        $read = $fs.Read($buf, 0, 2)
        if ($read -ne 2 -or $buf[0] -ne 0x4D -or $buf[1] -ne 0x5A) {
            throw "Cabecalho MZ ausente ou invalido em: $FilePath"
        }
    } finally {
        $fs.Dispose()
    }
}

function Expand-ZipSafe {
    param(
        [Parameter(Mandatory = $true)][string]$ZipPath,
        [Parameter(Mandatory = $true)][string]$DestDir
    )
    [IO.Directory]::CreateDirectory($DestDir) | Out-Null
    $maxUncompressed = [int64](512 * 1024 * 1024)
    $totalUncompressed = [int64]0
    $archive = [System.IO.Compression.ZipFile]::OpenRead($ZipPath)
    try {
        foreach ($entry in $archive.Entries) {
            $name = $entry.FullName
            if ($name.EndsWith('/') -or $name.EndsWith('\')) {
                $relDir = $name.TrimEnd('/', '\')
                if ($relDir) {
                    $targetDir = Assert-SafeRelativePath -BaseDir $DestDir -RelPath $relDir
                    [IO.Directory]::CreateDirectory($targetDir) | Out-Null
                }
                continue
            }
            $totalUncompressed += $entry.Length
            if ($totalUncompressed -gt $maxUncompressed) {
                throw 'Pacote excede o limite descomprimido de 512 MiB.'
            }
            $targetFile = Assert-SafeRelativePath -BaseDir $DestDir -RelPath $name
            $parent = [IO.Path]::GetDirectoryName($targetFile)
            if ($parent) {
                [IO.Directory]::CreateDirectory($parent) | Out-Null
            }
            [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $targetFile, $false)
        }
    } finally {
        $archive.Dispose()
    }
}

function Assert-StagedInstall {
    param([Parameter(Mandatory = $true)][string]$Dir)
    Assert-NotReparsePoint -Path $Dir -MustExist -MustBeDir

    $allItems = @(Get-ChildItem -LiteralPath $Dir -Recurse -Force)
    foreach ($item in $allItems) {
        if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
            throw "Item com reparse point recusado no pacote: $($item.FullName)"
        }
        if (-not $item.PSIsContainer -and ($item.Extension -ieq '.exe' -or $item.Extension -ieq '.dll')) {
            Assert-MZHeader -FilePath $item.FullName
        }
    }

    $sumsPath = Join-Path $Dir 'SHA256SUMS.txt'
    $binsPath = Join-Path $Dir 'binarios.json'
    $hasSums = Test-Path -LiteralPath $sumsPath
    $hasBins = Test-Path -LiteralPath $binsPath
    if (-not $hasSums -and -not $hasBins) {
        throw 'Pacote sem SHA256SUMS.txt ou binarios.json.'
    }

    if ($hasSums) {
        Assert-NotReparsePoint -Path $sumsPath -MustExist -MustBeFile
        $lines = [IO.File]::ReadAllLines($sumsPath)
        $checked = 0
        foreach ($line in $lines) {
            $trimmed = $line.TrimEnd("`r", "`n")
            if ([string]::IsNullOrWhiteSpace($trimmed)) { continue }
            if ($trimmed -notmatch '^([0-9a-fA-F]{64})  (.+)$') {
                throw "Linha invalida em SHA256SUMS.txt: $trimmed"
            }
            $expected = $Matches[1].ToLowerInvariant()
            $rel = $Matches[2]
            $target = Assert-SafeRelativePath -BaseDir $Dir -RelPath $rel
            Assert-NotReparsePoint -Path $target -MustExist -MustBeFile
            $actual = (Get-Sha256Hex -Path $target)
            if ($actual -ne $expected) {
                throw "SHA-256 divergente em $rel"
            }
            $checked++
        }
        if ($checked -eq 0) {
            throw 'SHA256SUMS.txt vazio.'
        }
    }

    if ($hasBins) {
        Assert-NotReparsePoint -Path $binsPath -MustExist -MustBeFile
        $parsed = Get-Content -LiteralPath $binsPath -Raw -Encoding UTF8 | ConvertFrom-Json
        $entries = @($parsed)
        if ($entries.Count -eq 0) {
            throw 'binarios.json vazio.'
        }
        foreach ($entry in $entries) {
            $rel = [string]$entry.file
            $expectedRaw = if ($null -ne $entry.sha256) { [string]$entry.sha256 } else { [string]$entry.Hash }
            if ([string]::IsNullOrWhiteSpace($rel) -or $expectedRaw -notmatch '^[0-9a-fA-F]{64}$') {
                throw "Entrada invalida em binarios.json: $rel"
            }
            $target = Assert-SafeRelativePath -BaseDir $Dir -RelPath $rel
            Assert-NotReparsePoint -Path $target -MustExist -MustBeFile
            $actual = (Get-Sha256Hex -Path $target)
            if ($actual -ne $expectedRaw.ToLowerInvariant()) {
                throw "SHA-256 divergente em binarios.json para $rel"
            }
        }
    }

    $streamExe = Join-Path $Dir 'stream.exe'
    Assert-NotReparsePoint -Path $streamExe -MustExist -MustBeFile
}

function Get-RelativeFileHashes {
    param([Parameter(Mandatory = $true)][string]$Dir)
    $baseFull = [IO.Path]::GetFullPath($Dir).TrimEnd('\') + '\'
    $map = @{}
    $files = @(Get-ChildItem -LiteralPath $Dir -Recurse -File -Force)
    foreach ($f in $files) {
        if (($f.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
            throw "Reparse point recusado durante verificacao: $($f.FullName)"
        }
        $rel = $f.FullName.Substring($baseFull.Length).Replace('\', '/')
        $map[$rel] = (Get-Sha256Hex -Path $f.FullName)
    }
    return $map
}

function Assert-BackupRoundTrip {
    param(
        [Parameter(Mandatory = $true)][string]$SourceDir,
        [Parameter(Mandatory = $true)][string]$ZipPath,
        [Parameter(Mandatory = $true)][string]$VerifyDir
    )
    Expand-ZipSafe -ZipPath $ZipPath -DestDir $VerifyDir
    $srcHashes = Get-RelativeFileHashes -Dir $SourceDir
    $dstHashes = Get-RelativeFileHashes -Dir $VerifyDir
    if ($srcHashes.Count -ne $dstHashes.Count) {
        throw "Backup divergente na contagem de arquivos ($($srcHashes.Count) vs $($dstHashes.Count))."
    }
    foreach ($k in $srcHashes.Keys) {
        if (-not $dstHashes.ContainsKey($k) -or $dstHashes[$k] -ne $srcHashes[$k]) {
            throw "Backup divergente no arquivo: $k"
        }
    }
}

function Assert-NoRunningInstallProcess {
    param([Parameter(Mandatory = $true)][string]$Dir)
    $prefix = [IO.Path]::GetFullPath($Dir).TrimEnd('\') + '\'
    $procs = Get-Process -ErrorAction SilentlyContinue
    foreach ($p in $procs) {
        $pPath = $null
        try { $pPath = $p.Path } catch { $pPath = $null }
        if ($pPath -and $pPath.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) {
            throw "Encerre o processo em execucao antes de atualizar: $pPath"
        }
    }
}

if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    throw 'Informe -InstallDir.'
}
$fullInstallDir = [IO.Path]::GetFullPath($InstallDir)
$parentDir = [IO.Path]::GetDirectoryName($fullInstallDir)
if ([string]::IsNullOrWhiteSpace($parentDir)) {
    throw "InstallDir nao pode ser raiz do volume: $fullInstallDir"
}

Assert-NotReparsePoint -Path $parentDir -MustExist -MustBeDir
Assert-NotReparsePoint -Path $fullInstallDir

if ([string]::IsNullOrWhiteSpace($RollbackDir)) {
    $RollbackDir = Join-Path $parentDir 'rollback'
}
$fullRollbackDir = [IO.Path]::GetFullPath($RollbackDir)
$rollbackParent = [IO.Path]::GetDirectoryName($fullRollbackDir)
if ($rollbackParent) {
    Assert-NotReparsePoint -Path $rollbackParent
}
Assert-NotReparsePoint -Path $fullRollbackDir

$isRestore = -not [string]::IsNullOrWhiteSpace($Restore)
if ($isRestore -and -not [string]::IsNullOrWhiteSpace($UpdateDir)) {
    throw 'Nao combine -Restore com -UpdateDir.'
}

$rand = ([guid]::NewGuid().ToString('N')).Substring(0, 8)
$stageDir = Join-Path $parentDir (".stream-stage-$rand")
$oldDir = Join-Path $parentDir (".stream-old-$rand")
$workDir = Join-Path $parentDir (".stream-work-$rand")

try {
    if ($isRestore) {
        if ($Restore -cnotmatch '^[0-9]{8}-[0-9]{6}-[a-zA-Z0-9]{6,12}$') {
            throw "Identificador de rollback invalido: $Restore"
        }
        Assert-NotReparsePoint -Path $fullRollbackDir -MustExist -MustBeDir
        $backupEntryDir = Join-Path $fullRollbackDir $Restore
        Assert-NotReparsePoint -Path $backupEntryDir -MustExist -MustBeDir
        $backupZip = Join-Path $backupEntryDir 'Stream.zip'
        $backupSha = Join-Path $backupEntryDir 'Stream.sha256'
        Assert-NotReparsePoint -Path $backupZip -MustExist -MustBeFile
        Assert-NotReparsePoint -Path $backupSha -MustExist -MustBeFile

        $expectedSha = ([IO.File]::ReadAllText($backupSha)).Trim().ToLowerInvariant()
        if ($expectedSha -notmatch '^[0-9a-f]{64}$') {
            throw 'Stream.sha256 invalido.'
        }
        $actualSha = (Get-Sha256Hex -Path $backupZip)
        if ($actualSha -ne $expectedSha) {
            throw 'SHA-256 do backup nao confere com Stream.sha256.'
        }

        Expand-ZipSafe -ZipPath $backupZip -DestDir $stageDir
        Assert-StagedInstall -Dir $stageDir
    } else {
        if ([string]::IsNullOrWhiteSpace($UpdateDir)) { throw 'Informe -UpdateDir.' }
        if ($Channel -ne 'beta' -and $Channel -ne 'stable') { throw 'Channel deve ser beta ou stable.' }
        if ([string]::IsNullOrWhiteSpace($PublicKey)) { throw 'Informe -PublicKey.' }
        if ([string]::IsNullOrWhiteSpace($ArchiveName) -or $ArchiveName -match '[/\\]' -or $ArchiveName -eq '.' -or $ArchiveName -eq '..') {
            throw "Nome de arquivo invalido: $ArchiveName"
        }

        Assert-NotReparsePoint -Path $fullInstallDir -MustExist -MustBeDir
        $streamExe = Join-Path $fullInstallDir 'stream.exe'
        Assert-NotReparsePoint -Path $streamExe -MustExist -MustBeFile

        $fullUpdateDir = [IO.Path]::GetFullPath($UpdateDir)
        Assert-NotReparsePoint -Path $fullUpdateDir -MustExist -MustBeDir
        $fullPublicKey = [IO.Path]::GetFullPath($PublicKey)
        Assert-NotReparsePoint -Path $fullPublicKey -MustExist -MustBeFile

        $manifestPath = Join-Path $fullUpdateDir 'Stream.json'
        $sigPath = Join-Path $fullUpdateDir 'Stream.sig'
        $archivePath = Join-Path $fullUpdateDir $ArchiveName
        Assert-NotReparsePoint -Path $manifestPath -MustExist -MustBeFile
        Assert-NotReparsePoint -Path $sigPath -MustExist -MustBeFile
        Assert-NotReparsePoint -Path $archivePath -MustExist -MustBeFile

        $effectiveBuild = 0
        if ($PSBoundParameters.ContainsKey('CurrentBuild')) {
            if ($CurrentBuild -lt 0) { throw 'CurrentBuild deve ser >= 0.' }
            $effectiveBuild = $CurrentBuild
        } else {
            $buildFile = Join-Path $fullInstallDir 'build.txt'
            if (Test-Path -LiteralPath $buildFile) {
                Assert-NotReparsePoint -Path $buildFile -MustExist -MustBeFile
                $rawBuild = ([IO.File]::ReadAllText($buildFile)).Trim()
                $parsedBuild = 0
                if (-not [int]::TryParse($rawBuild, [ref]$parsedBuild) -or $parsedBuild -lt 0) {
                    throw "Conteudo invalido em build.txt: $rawBuild"
                }
                $effectiveBuild = $parsedBuild
            }
        }

        $verifyOutput = & $streamExe 'update-verify' $fullUpdateDir $Channel $fullPublicKey "$effectiveBuild" $ArchiveName
        if ($LASTEXITCODE -ne 0) {
            throw "Verificacao do manifesto de atualizacao falhou (codigo $LASTEXITCODE)."
        }
        $lastLine = (($verifyOutput | Select-Object -Last 1) -as [string]).Trim()
        $newBuild = 0
        if (-not [int]::TryParse($lastLine, [ref]$newBuild) -or $newBuild -le $effectiveBuild) {
            throw "Build retornado invalido: $lastLine"
        }

        Expand-ZipSafe -ZipPath $archivePath -DestDir $stageDir
        Assert-StagedInstall -Dir $stageDir
        [IO.File]::WriteAllText((Join-Path $stageDir 'build.txt'), "$newBuild`n", [Text.UTF8Encoding]::new($false))

        $existingItems = @(Get-ChildItem -LiteralPath $fullInstallDir -Force)
        if ($existingItems.Count -gt 0) {
            [IO.Directory]::CreateDirectory($fullRollbackDir) | Out-Null
            Assert-NotReparsePoint -Path $fullRollbackDir -MustExist -MustBeDir

            $backupId = "$(Get-Date -Format 'yyyyMMdd-HHmmss')-$rand"
            $backupEntryDir = Join-Path $fullRollbackDir $backupId
            [IO.Directory]::CreateDirectory($backupEntryDir) | Out-Null
            $backupZip = Join-Path $backupEntryDir 'Stream.zip'
            [System.IO.Compression.ZipFile]::CreateFromDirectory(
                $fullInstallDir,
                $backupZip,
                [System.IO.Compression.CompressionLevel]::Optimal,
                $false
            )
            $verifyExtractDir = Join-Path $workDir 'backup-verify'
            Assert-BackupRoundTrip -SourceDir $fullInstallDir -ZipPath $backupZip -VerifyDir $verifyExtractDir
            $backupDigest = (Get-Sha256Hex -Path $backupZip)
            [IO.File]::WriteAllText((Join-Path $backupEntryDir 'Stream.sha256'), "$backupDigest`n", [Text.UTF8Encoding]::new($false))
            Write-Host "Backup anterior em $backupEntryDir (ID: $backupId)"
        }
    }

    Assert-NoRunningInstallProcess -Dir $fullInstallDir
    $hadExisting = Test-Path -LiteralPath $fullInstallDir
    $movedOld = $false
    $movedNew = $false

    try {
        if ($hadExisting) {
            [IO.Directory]::Move($fullInstallDir, $oldDir)
            $movedOld = $true
        }
        if ($SimulateSwapFailure) {
            throw 'Falha simulada durante a troca atomica.'
        }
        [IO.Directory]::Move($stageDir, $fullInstallDir)
        $movedNew = $true

        Assert-StagedInstall -Dir $fullInstallDir
        if ($movedOld -and (Test-Path -LiteralPath $oldDir)) {
            Remove-Item -LiteralPath $oldDir -Recurse -Force -ErrorAction SilentlyContinue
        }
    } catch {
        if ($movedNew -and (Test-Path -LiteralPath $fullInstallDir)) {
            try {
                $failedDir = Join-Path $parentDir (".stream-failed-$rand")
                [IO.Directory]::Move($fullInstallDir, $failedDir)
                Remove-Item -LiteralPath $failedDir -Recurse -Force -ErrorAction SilentlyContinue
            } catch {}
        }
        if ($movedOld -and (Test-Path -LiteralPath $oldDir) -and -not (Test-Path -LiteralPath $fullInstallDir)) {
            [IO.Directory]::Move($oldDir, $fullInstallDir)
        }
        throw
    }

    Write-Host "Instalacao concluida em $fullInstallDir"
} finally {
    foreach ($tmp in @($stageDir, $workDir)) {
        if (Test-Path -LiteralPath $tmp) {
            Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
