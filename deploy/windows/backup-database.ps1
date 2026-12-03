param(
    [string]$InstallRoot = 'C:\JXC',
    [int]$RetentionDays = 30
)

$ErrorActionPreference = 'Stop'
$binary = Join-Path $InstallRoot 'jxc-server.exe'
$database = Join-Path $InstallRoot 'jxc.db'
$backupDirectory = Join-Path $InstallRoot 'backups'
$logDirectory = Join-Path $InstallRoot 'logs'
if (-not (Test-Path $binary)) { throw "JXC binary not found: $binary" }
if (-not (Test-Path $database)) { throw "JXC database not found: $database" }
New-Item -ItemType Directory -Path $backupDirectory, $logDirectory -Force | Out-Null
$drive = [System.IO.Path]::GetPathRoot($InstallRoot)
$freeBytes = (Get-PSDrive -Name $drive.Substring(0, 1)).Free
if ($null -ne $freeBytes -and $freeBytes -lt 2GB) {
    throw "Less than 2 GB free on $drive; backup aborted to protect the system disk."
}
$timestamp = Get-Date -Format 'yyyyMMddHHmmss'
$backup = Join-Path $backupDirectory "jxc-$timestamp.db"
$log = Join-Path $logDirectory 'backup.log'
try {
    & $binary backup --database $database --output $backup 2>&1 | Out-File -LiteralPath $log -Append -Encoding utf8
    if ($LASTEXITCODE -ne 0) { throw "SQLite backup command failed. See $log" }
    $hash = (Get-FileHash -LiteralPath $backup -Algorithm SHA256).Hash
    $manifest = [ordered]@{
        created_at = (Get-Date).ToString('o')
        database = $database
        backup = $backup
        bytes = (Get-Item -LiteralPath $backup).Length
        sha256 = $hash
    }
    [System.IO.File]::WriteAllText(
        (Join-Path $backupDirectory "jxc-$timestamp.json"),
        ($manifest | ConvertTo-Json),
        [System.Text.UTF8Encoding]::new($false)
    )
    Get-ChildItem -LiteralPath $backupDirectory -Filter 'jxc-*.db' |
        Where-Object { $_.LastWriteTime -lt (Get-Date).AddDays(-$RetentionDays) } |
        Remove-Item -Force
    Get-ChildItem -LiteralPath $backupDirectory -Filter 'jxc-*.json' |
        Where-Object { $_.LastWriteTime -lt (Get-Date).AddDays(-$RetentionDays) } |
        Remove-Item -Force
    Write-Host "Backup completed: $backup"
} catch {
    $_ | Out-File -LiteralPath $log -Append -Encoding utf8
    throw
}
