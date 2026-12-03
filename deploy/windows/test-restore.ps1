param(
    [Parameter(Mandatory = $true)]
    [string]$Backup,
    [string]$InstallRoot = 'C:\JXC',
    [string]$ExpectedSha256
)

#Requires -RunAsAdministrator

$ErrorActionPreference = 'Stop'
$binary = Join-Path $InstallRoot 'jxc-server.exe'
$backupPath = (Resolve-Path $Backup).Path
if (-not (Test-Path $binary)) { throw "JXC binary not found: $binary" }
if ($ExpectedSha256) {
    $actual = (Get-FileHash -LiteralPath $backupPath -Algorithm SHA256).Hash
    if ($actual -ne $ExpectedSha256) { throw 'Backup SHA-256 does not match the manifest.' }
}
$drillRoot = Join-Path $InstallRoot ('restore-drills\' + (Get-Date -Format 'yyyyMMddHHmmss'))
New-Item -ItemType Directory -Path $drillRoot -Force | Out-Null
$restored = Join-Path $drillRoot 'jxc-restored.db'
Copy-Item -LiteralPath $backupPath -Destination $restored
$env:JXC_PROFILE = 'windows-single'
$env:WEB_MODE = 'embedded'
$env:SQLITE_PATH = $restored
$env:RUN_MIGRATIONS = 'true'
$env:MIGRATE_ONLY = 'true'
$env:RUST_LOG = 'info'
& $binary 2>&1 | Out-File -LiteralPath (Join-Path $drillRoot 'migration.log') -Encoding utf8
if ($LASTEXITCODE -ne 0) { throw "Restore drill failed. See $drillRoot" }
$result = [ordered]@{
    verified_at = (Get-Date).ToString('o')
    source_backup = $backupPath
    sha256 = (Get-FileHash -LiteralPath $restored -Algorithm SHA256).Hash
    result = 'passed'
}
$result | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $drillRoot 'result.json') -Encoding utf8
Write-Host "Restore drill passed. Isolated restored database: $restored"
