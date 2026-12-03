param(
    [Parameter(Mandatory = $true)]
    [string]$Binary,
    [string]$ExistingDatabase,
    [string]$InstallRoot = 'C:\JXC',
    [string]$Domain,
    [string]$LanIp,
    [string]$CaddyBinary,
    [string]$CaddyConfig = 'C:\Caddy\Caddyfile',
    [string]$CaddyData = 'C:\Caddy\Data',
    [string]$CaddyLogs = 'C:\Caddy\Logs',
    [string]$AdminPassword,
    [switch]$SkipStart
)

#Requires -RunAsAdministrator

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$binaryPath = (Resolve-Path $Binary).Path
$existingDatabasePath = if ($ExistingDatabase) { (Resolve-Path $ExistingDatabase).Path } else { $null }
if (-not (Test-Path (Join-Path $root 'backup-database.ps1'))) {
    throw 'Deployment assets are incomplete: backup-database.ps1 is missing.'
}
$adminPasswordProvided = -not [string]::IsNullOrEmpty($AdminPassword)
$newDatabase = -not (Test-Path (Join-Path $InstallRoot 'jxc.db')) -and -not $existingDatabasePath
if ($newDatabase -and -not $adminPasswordProvided) {
    throw 'A new database requires -AdminPassword. Use a unique password of at least 12 characters.'
}
if ($adminPasswordProvided -and $AdminPassword.Length -lt 12) {
    throw '-AdminPassword must contain at least 12 characters.'
}
if (-not $Domain -and -not $LanIp) {
    throw 'Provide -Domain for public HTTPS, -LanIp for LAN HTTPS, or both.'
}
if ($LanIp) {
    $parsedIp = $null
    if (-not [System.Net.IPAddress]::TryParse($LanIp, [ref]$parsedIp)) {
        throw "-LanIp must be an IPv4 address, not a hostname: $LanIp"
    }
}
$bundledCaddy = Join-Path $root 'caddy.exe'
$useBundledCaddy = $false
if ($CaddyBinary) {
    $caddy = (Resolve-Path -LiteralPath $CaddyBinary).Path
} elseif (Test-Path -LiteralPath $bundledCaddy) {
    $caddy = (Resolve-Path -LiteralPath $bundledCaddy).Path
    $useBundledCaddy = $true
} elseif (Test-Path -LiteralPath 'C:\Program Files\Caddy\caddy.exe') {
    $caddy = (Resolve-Path -LiteralPath 'C:\Program Files\Caddy\caddy.exe').Path
} else {
    $caddyCommand = Get-Command caddy.exe -ErrorAction SilentlyContinue
    if (-not $caddyCommand) { throw 'Caddy was not found. Use the bundled caddy.exe or pass -CaddyBinary with its full path.' }
    $caddy = $caddyCommand.Source
}
New-Item -ItemType Directory -Path $InstallRoot, (Join-Path $InstallRoot 'backups'), (Join-Path $InstallRoot 'logs') -Force | Out-Null
if ($useBundledCaddy) {
    $installRootPath = (Resolve-Path $InstallRoot).Path
    $installedCaddy = Join-Path $installRootPath 'caddy.exe'
    if ((Test-Path -LiteralPath $installedCaddy) -and $caddy -ne $installedCaddy) {
        $existingCaddyTask = Get-ScheduledTask -TaskName 'Caddy' -ErrorAction SilentlyContinue
        if ($existingCaddyTask -and $existingCaddyTask.State -eq 'Running') {
            Stop-ScheduledTask -TaskName 'Caddy'
            $caddyDeadline = (Get-Date).AddSeconds(30)
            while ((Get-ScheduledTask -TaskName 'Caddy').State -eq 'Running' -and (Get-Date) -lt $caddyDeadline) {
                Start-Sleep -Milliseconds 500
            }
        }
        $installedCaddyProcesses = Get-CimInstance Win32_Process -Filter "Name='caddy.exe'" |
            Where-Object { $_.ExecutablePath -eq $installedCaddy }
        foreach ($process in $installedCaddyProcesses) { Stop-Process -Id $process.ProcessId -Force }
    }
    if ($caddy -ne $installedCaddy) { Copy-Item -LiteralPath $caddy -Destination $installedCaddy -Force }
    $caddy = $installedCaddy
}
if ($useBundledCaddy) {
    $caddyLicenseSource = Join-Path $root 'CADDY-LICENSE.txt'
    if (-not (Test-Path -LiteralPath $caddyLicenseSource)) { throw 'Bundled Caddy license file is missing.' }
    $caddyLicenseTarget = Join-Path (Resolve-Path $InstallRoot).Path 'CADDY-LICENSE.txt'
    if ($caddyLicenseSource -ne $caddyLicenseTarget) { Copy-Item -LiteralPath $caddyLicenseSource -Destination $caddyLicenseTarget -Force }
}
$caddyVersionOutput = @(& $caddy version 2>&1)
if ($LASTEXITCODE -ne 0) { throw 'The selected Caddy binary could not be executed.' }
Write-Host "Using Caddy: $caddy"
if ($existingDatabasePath) {
    if (Test-Path (Join-Path $InstallRoot 'jxc.db')) { throw 'ExistingDatabase cannot overwrite an existing production database.' }
    & $binaryPath backup --database $existingDatabasePath --output (Join-Path $InstallRoot 'jxc.db')
    if ($LASTEXITCODE -ne 0) { throw 'Existing database migration backup failed.' }
}

$appTask = 'JXCApp'
$existingTask = Get-ScheduledTask -TaskName $appTask -ErrorAction SilentlyContinue
if ($existingTask) {
    if ($existingTask.State -eq 'Running') {
        Stop-ScheduledTask -TaskName $appTask
        $deadline = (Get-Date).AddSeconds(30)
        while ((Get-ScheduledTask -TaskName $appTask).State -eq 'Running' -and (Get-Date) -lt $deadline) {
            Start-Sleep -Milliseconds 500
        }
    }
    $processes = Get-CimInstance Win32_Process -Filter "Name='jxc-server.exe'" |
        Where-Object { $_.ExecutablePath -eq (Join-Path $InstallRoot 'jxc-server.exe') }
    foreach ($process in $processes) { Stop-Process -Id $process.ProcessId -Force }
}

if (-not $newDatabase -and (Test-Path (Join-Path $InstallRoot 'jxc-server.exe'))) {
    $upgradeBackup = Join-Path $InstallRoot ('backups\pre-upgrade-' + (Get-Date -Format 'yyyyMMddHHmmss') + '.db')
    & (Join-Path $InstallRoot 'jxc-server.exe') backup --output $upgradeBackup
    if ($LASTEXITCODE -ne 0) { throw "Pre-upgrade backup failed: $upgradeBackup" }
}

Copy-Item -LiteralPath $binaryPath -Destination (Join-Path $InstallRoot 'jxc-server.exe') -Force
Copy-Item -LiteralPath (Join-Path $root 'backup-database.ps1') -Destination $InstallRoot -Force
Copy-Item -LiteralPath (Join-Path $root 'test-restore.ps1') -Destination $InstallRoot -Force
Copy-Item -LiteralPath (Join-Path $root 'ensure-running.ps1') -Destination $InstallRoot -Force
$envPath = Join-Path $InstallRoot '.env'
$currentSid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
if (Test-Path $envPath) {
    & icacls.exe $envPath /grant:r "*$($currentSid):(F)" | Out-Null
}
$envLines = @(
    'JXC_PROFILE=windows-single',
    'WEB_MODE=embedded',
    'RATE_LIMIT_MODE=local',
    'RUN_MIGRATIONS=true',
    'MIGRATE_ONLY=false',
    'HOST=127.0.0.1',
    'PORT=3000',
    "FRONTEND_ORIGIN=https://$(if ($Domain) { $Domain } else { $LanIp })",
    'COOKIE_SECURE=true',
    'SESSION_TTL_HOURS=12',
    'BOOTSTRAP_TENANT_NAME=Production',
    'BOOTSTRAP_ADMIN_USERNAME=admin'
)
if ($adminPasswordProvided -or $newDatabase) {
    $envLines += "BOOTSTRAP_ADMIN_PASSWORD=$AdminPassword"
} elseif (Test-Path $envPath) {
    $existingPasswordLine = Get-Content -LiteralPath $envPath | Where-Object { $_ -match '^BOOTSTRAP_ADMIN_PASSWORD=' } | Select-Object -First 1
    if ($existingPasswordLine) { $envLines += $existingPasswordLine }
}
$envLines += 'RUST_LOG=info'
[System.IO.File]::WriteAllLines($envPath, $envLines, [System.Text.UTF8Encoding]::new($false))
$acl = Get-Acl $envPath
$acl.SetAccessRuleProtection($true, $false)
$acl.SetAccessRule([System.Security.AccessControl.FileSystemAccessRule]::new([System.Security.Principal.SecurityIdentifier]::new($currentSid), 'FullControl', 'Allow'))
foreach ($rule in $acl.GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier])) {
    if ($rule.IdentityReference.Value -notin @('S-1-5-18', 'S-1-5-32-544', $currentSid)) {
        $acl.RemoveAccessRuleSpecific($rule)
    }
}
Set-Acl -LiteralPath $envPath -AclObject $acl

$appArguments = '/d /c ""' + $InstallRoot + '\jxc-server.exe" >> "' + $InstallRoot + '\logs\app.log" 2>&1"'
$appAction = New-ScheduledTaskAction -Execute $env:ComSpec -Argument $appArguments -WorkingDirectory $InstallRoot
$appTrigger = New-ScheduledTaskTrigger -AtStartup
$appSettings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -ExecutionTimeLimit ([TimeSpan]::Zero) -StartWhenAvailable
$principal = New-ScheduledTaskPrincipal -UserId ("$env:USERDOMAIN\$env:USERNAME") -LogonType S4U -RunLevel Highest
Register-ScheduledTask -TaskName $appTask -Action $appAction -Trigger $appTrigger -Settings $appSettings -Principal $principal -Force | Out-Null

$watchdogAction = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -ExecutionPolicy Bypass -File `"$InstallRoot\ensure-running.ps1`" -InstallRoot `"$InstallRoot`" -CaddyBinary `"$caddy`""
$watchdogTrigger = New-ScheduledTaskTrigger -Once -At (Get-Date) -RepetitionInterval (New-TimeSpan -Minutes 1) -RepetitionDuration ([TimeSpan]::FromDays(3650))
Register-ScheduledTask -TaskName 'JXCWatchdog' -Action $watchdogAction -Trigger $watchdogTrigger -Settings $appSettings -Principal $principal -Force | Out-Null
if (-not (Get-ScheduledTask -TaskName 'JXCWatchdog' -ErrorAction SilentlyContinue)) { throw 'JXCWatchdog registration failed.' }

$backupAction = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -ExecutionPolicy Bypass -File `"$InstallRoot\backup-database.ps1`" -InstallRoot `"$InstallRoot`""
$backupTrigger = New-ScheduledTaskTrigger -Daily -At '02:00'
Register-ScheduledTask -TaskName 'JXCBackup' -Action $backupAction -Trigger $backupTrigger -Settings $appSettings -Principal $principal -Force | Out-Null

$cleanupAction = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -ExecutionPolicy Bypass -Command `"Get-ChildItem -LiteralPath '$InstallRoot\logs' -Filter '*.log' | Where-Object LastWriteTime -lt (Get-Date).AddDays(-30) | Remove-Item -Force`""
Register-ScheduledTask -TaskName 'JXCLogCleanup' -Action $cleanupAction -Trigger $backupTrigger -Settings $appSettings -Principal $principal -Force | Out-Null

New-Item -ItemType Directory -Path (Split-Path -Parent $CaddyConfig), $CaddyData, $CaddyLogs -Force | Out-Null
$sites = @()
if ($Domain) { $sites += $Domain }
if ($LanIp) { $sites += "https://$LanIp" }
$sites += 'https://localhost', 'https://127.0.0.1'
$email = if ($Domain) { 'admin@' + $Domain } else { 'admin@localhost' }
$caddyLines = @('{', "    email $email", '}', '')
foreach ($site in $sites) {
    $caddyLines += "$site {"
    if ($site -ne $Domain) { $caddyLines += '    tls internal' }
    $caddyLines += @('    encode zstd gzip', '    reverse_proxy 127.0.0.1:3000 {', '    }', '    log {', "        output file `"$CaddyLogs\$($site -replace '[^A-Za-z0-9.-]', '_').log`" {", '            roll_size 20MiB', '            roll_keep 10', '        }', '    }', '    }', '')
}
$caddyLines += 'http://localhost:8080 {'
$caddyLines += '    redir https://localhost{uri} permanent'
$caddyLines += '}'
[System.IO.File]::WriteAllLines($CaddyConfig, $caddyLines, [System.Text.UTF8Encoding]::new($false))

$previousErrorAction = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
$caddyValidate = & $caddy validate --config $CaddyConfig --adapter caddyfile 2>&1
$caddyExitCode = $LASTEXITCODE
$ErrorActionPreference = $previousErrorAction
$caddyValidate | Write-Host
if ($caddyExitCode -ne 0) { throw 'Caddyfile validation failed.' }
$caddyCommand = "`$env:XDG_DATA_HOME='$CaddyData'; `$env:XDG_CONFIG_HOME='$CaddyData\config'; & '$caddy' run --config '$CaddyConfig' --adapter caddyfile *>&1 | Out-File -LiteralPath '$CaddyLogs\caddy.log' -Append -Encoding utf8; exit `$LASTEXITCODE"
$caddyAction = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -ExecutionPolicy Bypass -Command `"$caddyCommand`"" -WorkingDirectory (Split-Path -Parent $CaddyConfig)
$existingCaddyTask = Get-ScheduledTask -TaskName 'Caddy' -ErrorAction SilentlyContinue
if ($existingCaddyTask -and $existingCaddyTask.State -eq 'Running') {
    Stop-ScheduledTask -TaskName 'Caddy'
    $caddyDeadline = (Get-Date).AddSeconds(30)
    while ((Get-ScheduledTask -TaskName 'Caddy').State -eq 'Running' -and (Get-Date) -lt $caddyDeadline) {
        Start-Sleep -Milliseconds 500
    }
}
$caddyProcesses = Get-CimInstance Win32_Process -Filter "Name='caddy.exe'" |
    Where-Object { $_.ExecutablePath -eq $caddy -or ($_.CommandLine -and $_.CommandLine.Contains($CaddyConfig)) }
foreach ($process in $caddyProcesses) { Stop-Process -Id $process.ProcessId -Force }
$caddySettings = New-ScheduledTaskSettingsSet -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -ExecutionTimeLimit ([TimeSpan]::Zero) -StartWhenAvailable
Register-ScheduledTask -TaskName 'Caddy' -Action $caddyAction -Trigger $appTrigger -Settings $caddySettings -Principal $principal -Force | Out-Null
$firewallRule = Get-NetFirewallRule -DisplayName 'JXC Caddy HTTPS' -ErrorAction SilentlyContinue
if (-not $firewallRule) {
    New-NetFirewallRule -DisplayName 'JXC Caddy HTTPS' -Direction Inbound -Action Allow -Protocol TCP -LocalPort 80,443 -Program $caddy -Profile Any | Out-Null
} elseif ($firewallRule.Program -ne $caddy) {
    Set-NetFirewallRule -InputObject $firewallRule -Program $caddy
}
Start-ScheduledTask -TaskName 'Caddy'

$localRoot = Join-Path $CaddyData 'caddy\pki\authorities\local\root.crt'
$legacyRoot = Join-Path $env:LOCALAPPDATA 'Caddy\pki\authorities\local\root.crt'
$rootDeadline = (Get-Date).AddSeconds(10)
while (-not (Test-Path $localRoot) -and (Get-Date) -lt $rootDeadline) { Start-Sleep -Milliseconds 500 }
if (-not (Test-Path $localRoot) -and (Test-Path $legacyRoot)) { $localRoot = $legacyRoot }
if (Test-Path $localRoot) {
    $certutil = Join-Path $env:WINDIR 'System32\certutil.exe'
    & $certutil -addstore -f Root $localRoot | Out-Null
    Write-Host 'Caddy local root certificate installed for this machine. Other LAN clients must trust it separately.'
}

if (-not $SkipStart) {
    Start-ScheduledTask -TaskName $appTask
    $deadline = (Get-Date).AddSeconds(30)
    $ready = $false
    while ((Get-Date) -lt $deadline) {
        try {
            $response = Invoke-WebRequest -Uri 'http://127.0.0.1:3000/health/ready' -UseBasicParsing -TimeoutSec 2
            if ($response.StatusCode -eq 200) { $ready = $true; break }
        } catch { Start-Sleep -Seconds 1 }
    }
    if (-not $ready) {
        Get-Content -LiteralPath (Join-Path $InstallRoot 'logs\app.log') -Tail 50 -ErrorAction SilentlyContinue
        throw 'JXC did not become ready. Scheduled task state: ' + (Get-ScheduledTask -TaskName $appTask).State
    }
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $InstallRoot 'backup-database.ps1') -InstallRoot $InstallRoot
    if ($LASTEXITCODE -ne 0) { throw 'Initial database backup failed.' }
}

Write-Host "Installed JXC at $InstallRoot"
Write-Host "Local: https://localhost"
if ($LanIp) { Write-Host "LAN: https://$LanIp" }
if ($Domain) { Write-Host "Public: https://$Domain" }
if ($adminPasswordProvided) {
    Write-Host 'Initial admin password was supplied. Change it in Security Settings after first login.'
}
