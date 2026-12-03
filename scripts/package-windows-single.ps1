[CmdletBinding()]
param(
    [string]$OutputDirectory,
    [string]$Version = '0.1.2',
    [string]$CaddyBinary,
    [string]$CaddyVersion = '2.11.9',
    [string]$CaddyExpectedSha256 = '2622E239C79DF700B0EB92CBD950D1EDEE365E155A7859F358F0E55F002DF591'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($CaddyBinary)) {
    $caddyCandidates = @('C:\Program Files\Caddy\caddy.exe')
    if ($env:LOCALAPPDATA) {
        $caddyCandidates += (Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Links\caddy.exe')
    }
    $caddyBinaryPath = $caddyCandidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if (-not $caddyBinaryPath) {
        $caddyCommand = Get-Command caddy.exe -ErrorAction SilentlyContinue
        if ($caddyCommand) { $caddyBinaryPath = $caddyCommand.Source }
    }
    if (-not $caddyBinaryPath) {
        throw 'Caddy was not found. Install it or pass -CaddyBinary with the full path to caddy.exe.'
    }
} else {
    $caddyBinaryPath = (Resolve-Path -LiteralPath $CaddyBinary).Path
}
$caddyVersionOutput = @(& $caddyBinaryPath version 2>&1)
if ($LASTEXITCODE -ne 0) { throw 'The selected Caddy binary could not be executed.' }
$caddyVersionText = ($caddyVersionOutput | Out-String).Trim()
if ($caddyVersionText -notmatch "^v$([regex]::Escape($CaddyVersion))(\s|$)") {
    throw "Expected Caddy v$CaddyVersion, but got: $caddyVersionText"
}
$caddyHash = (Get-FileHash -LiteralPath $caddyBinaryPath -Algorithm SHA256).Hash
if ($CaddyExpectedSha256 -and $caddyHash -ne $CaddyExpectedSha256) {
    throw "Caddy SHA-256 mismatch. Expected $CaddyExpectedSha256, got $caddyHash"
}
$caddyLicense = Join-Path $root 'deploy/windows/CADDY-LICENSE.txt'
if (-not (Test-Path -LiteralPath $caddyLicense)) { throw 'Caddy license file is missing.' }
if ([string]::IsNullOrWhiteSpace($OutputDirectory)) {
    $OutputDirectory = Join-Path $root ('target/release/jxc-windows-single-' + $Version)
}
Push-Location $root
try {
    & (Join-Path $root 'scripts/build-windows-single.ps1')
    $binary = Join-Path $root 'target/release/jxc-server.exe'
    & (Join-Path $root 'scripts/smoke-windows-single.ps1') -Binary $binary
    if ($LASTEXITCODE -ne 0) { throw 'Windows single-binary smoke test failed.' }

    if (Test-Path $OutputDirectory) { throw "Output already exists: $OutputDirectory" }
    New-Item -ItemType Directory -Path $OutputDirectory | Out-Null
    Copy-Item -LiteralPath $binary -Destination $OutputDirectory
    Copy-Item -LiteralPath $caddyBinaryPath -Destination (Join-Path $OutputDirectory 'caddy.exe')
    Copy-Item -LiteralPath $caddyLicense -Destination (Join-Path $OutputDirectory 'CADDY-LICENSE.txt')
    Copy-Item -LiteralPath (Join-Path $root 'deploy/windows/install-production.ps1') -Destination $OutputDirectory
    Copy-Item -LiteralPath (Join-Path $root 'deploy/windows/backup-database.ps1') -Destination $OutputDirectory
    Copy-Item -LiteralPath (Join-Path $root 'deploy/windows/test-restore.ps1') -Destination $OutputDirectory
    Copy-Item -LiteralPath (Join-Path $root 'deploy/windows/ensure-running.ps1') -Destination $OutputDirectory
    Copy-Item -LiteralPath (Join-Path $root 'deploy/windows/migrate-and-rotate.ps1') -Destination $OutputDirectory
    Copy-Item -LiteralPath (Join-Path $root 'deploy/windows/Caddyfile') -Destination $OutputDirectory
    Copy-Item -LiteralPath (Join-Path $root 'deploy/windows/README.md') -Destination $OutputDirectory
    $hash = Get-FileHash -LiteralPath $binary -Algorithm SHA256
    $manifest = [ordered]@{
        version = $Version
        created_at = (Get-Date).ToString('o')
        target = 'windows-x86_64-single'
        binary = 'jxc-server.exe'
        bytes = (Get-Item -LiteralPath $binary).Length
        sha256 = $hash.Hash
        caddy = [ordered]@{
            binary = 'caddy.exe'
            version = $CaddyVersion
            bytes = (Get-Item -LiteralPath $caddyBinaryPath).Length
            sha256 = $caddyHash
            source = "https://github.com/caddyserver/caddy/releases/tag/v$CaddyVersion"
            license_file = 'CADDY-LICENSE.txt'
            license_sha256 = (Get-FileHash -LiteralPath $caddyLicense -Algorithm SHA256).Hash
        }
    }
    [System.IO.File]::WriteAllText((Join-Path $OutputDirectory 'manifest.json'), ($manifest | ConvertTo-Json), [System.Text.UTF8Encoding]::new($false))
    Write-Host "Production package: $OutputDirectory"
    Write-Host "JXC SHA-256: $($hash.Hash)"
    Write-Host "Caddy v$CaddyVersion SHA-256: $caddyHash"
} finally {
    Pop-Location
}
