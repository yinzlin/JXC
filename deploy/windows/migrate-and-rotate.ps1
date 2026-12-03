param(
    [Parameter(Mandatory = $true)]
    [string]$Binary,
    [Parameter(Mandatory = $true)]
    [string]$SourceDatabase,
    [string]$CurrentPassword = 'admin12345',
    [string]$StagingDirectory,
    [string]$CredentialFile = 'C:\JXC\initial-credentials.txt'
)

#Requires -RunAsAdministrator

$ErrorActionPreference = 'Stop'
$binaryPath = (Resolve-Path $Binary).Path
$sourcePath = (Resolve-Path $SourceDatabase).Path
if ([string]::IsNullOrWhiteSpace($StagingDirectory)) {
    $StagingDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ('jxc-migrate-' + [guid]::NewGuid().ToString('N'))
}
New-Item -ItemType Directory -Path $StagingDirectory -Force | Out-Null
$stagedDatabase = Join-Path $StagingDirectory 'jxc.db'
& $binaryPath backup --database $sourcePath --output $stagedDatabase
if ($LASTEXITCODE -ne 0) { throw 'Staging database backup failed.' }

$bytes = [byte[]]::new(24)
$rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
$rng.GetBytes($bytes)
$rng.Dispose()
$newPassword = ([Convert]::ToBase64String($bytes).Replace('+', 'A').Replace('/', 'B').TrimEnd('=')) + 'aA1!'
$listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
$listener.Start()
$port = ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port
$listener.Stop()
$base = "http://127.0.0.1:$port"
$startInfo = [System.Diagnostics.ProcessStartInfo]::new()
$startInfo.FileName = $binaryPath
$startInfo.WorkingDirectory = $StagingDirectory
$startInfo.UseShellExecute = $false
$startInfo.RedirectStandardOutput = $true
$startInfo.RedirectStandardError = $true
$startInfo.Environment['JXC_PROFILE'] = 'windows-single'
$startInfo.Environment['SQLITE_PATH'] = $stagedDatabase
$startInfo.Environment['HOST'] = '127.0.0.1'
$startInfo.Environment['PORT'] = $port.ToString()
$startInfo.Environment['WEB_MODE'] = 'embedded'
$startInfo.Environment['COOKIE_SECURE'] = 'false'
$startInfo.Environment['FRONTEND_ORIGIN'] = $base
$startInfo.Environment['RUST_LOG'] = 'warn'
$process = [System.Diagnostics.Process]::Start($startInfo)
try {
    $ready = $false
    for ($attempt = 0; $attempt -lt 100; $attempt++) {
        try {
            if ((Invoke-WebRequest "$base/health/ready" -UseBasicParsing -TimeoutSec 1).StatusCode -eq 200) { $ready = $true; break }
        } catch { Start-Sleep -Milliseconds 100 }
    }
    if (-not $ready) { throw 'Staging server did not become ready.' }
    $session = [Microsoft.PowerShell.Commands.WebRequestSession]::new()
    $login = @{ username = 'admin'; password = $CurrentPassword } | ConvertTo-Json
    $null = Invoke-RestMethod "$base/api/auth/login" -Method Post -WebSession $session -ContentType 'application/json' -Body $login
    $change = @{ current_password = $CurrentPassword; new_password = $newPassword } | ConvertTo-Json
    $null = Invoke-RestMethod "$base/api/auth/password" -Method Post -WebSession $session -ContentType 'application/json' -Body $change
    $newSession = [Microsoft.PowerShell.Commands.WebRequestSession]::new()
    $newLogin = @{ username = 'admin'; password = $newPassword } | ConvertTo-Json
    $null = Invoke-RestMethod "$base/api/auth/login" -Method Post -WebSession $newSession -ContentType 'application/json' -Body $newLogin
    $null = Invoke-RestMethod "$base/api/auth/me" -WebSession $newSession

    $credentialDirectory = Split-Path -Parent $CredentialFile
    New-Item -ItemType Directory -Path $credentialDirectory -Force | Out-Null
    [System.IO.File]::WriteAllText($CredentialFile, "username=admin`r`npassword=$newPassword`r`n", [System.Text.UTF8Encoding]::new($false))
    $currentSid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    $acl = Get-Acl $CredentialFile
    $acl.SetAccessRuleProtection($true, $false)
    $acl.SetAccessRule([System.Security.AccessControl.FileSystemAccessRule]::new([System.Security.Principal.SecurityIdentifier]::new($currentSid), 'FullControl', 'Allow'))
    foreach ($rule in $acl.GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier])) {
        if ($rule.IdentityReference.Value -notin @('S-1-5-18', 'S-1-5-32-544', $currentSid)) { $acl.RemoveAccessRuleSpecific($rule) }
    }
    Set-Acl -LiteralPath $CredentialFile -AclObject $acl
    Write-Host "Password rotated. Credentials: $CredentialFile"
    Write-Host "Staged database: $stagedDatabase"
} finally {
    if (-not $process.HasExited) { Stop-Process -Id $process.Id -Force; $process.WaitForExit() }
    Remove-Variable newPassword -ErrorAction SilentlyContinue
}
