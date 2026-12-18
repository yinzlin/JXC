param(
    [Parameter(Mandatory = $true)]
    [string]$Binary,
    [string]$Password = 'smoke-test-password',
    [string]$DataDirectory
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path $Binary)) { throw "Binary not found: $Binary" }
if ([string]::IsNullOrWhiteSpace($DataDirectory)) {
    $DataDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ("jxc-smoke-" + [guid]::NewGuid().ToString('N'))
}
New-Item -ItemType Directory -Path $DataDirectory -Force | Out-Null
$AppDirectory = Join-Path $DataDirectory 'app'
New-Item -ItemType Directory -Path $AppDirectory -Force | Out-Null
$TestBinary = Join-Path $AppDirectory 'jxc-server.exe'
Copy-Item -LiteralPath (Resolve-Path $Binary).Path -Destination $TestBinary -Force

$listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
$listener.Start()
$port = ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port
$listener.Stop()
$base = "http://127.0.0.1:$port"

# 用赋值 $null 清除继承的环境变量（等价 Remove-Item Env:\*，但避免在某些
# 受限 shell 下 Remove-Item 被安全策略拦截）。
$env:JXC_PROFILE = $null
$env:SQLITE_PATH = $null
$env:WEB_MODE = 'embedded'
$env:RATE_LIMIT_MODE = 'local'
$env:DATABASE_MAX_CONNECTIONS = '2'
$env:HOST = '127.0.0.1'
$env:PORT = $port.ToString()
$env:FRONTEND_ORIGIN = $base
$env:COOKIE_SECURE = 'false'
$env:BOOTSTRAP_ADMIN_USERNAME = 'admin'
$env:BOOTSTRAP_ADMIN_PASSWORD = $Password
$env:RUN_MIGRATIONS = 'true'
$env:MIGRATE_ONLY = 'false'
$env:RUST_LOG = 'warn'

$startInfo = [System.Diagnostics.ProcessStartInfo]::new()
$startInfo.FileName = $TestBinary
$startInfo.UseShellExecute = $false
$startInfo.RedirectStandardOutput = $true
$startInfo.RedirectStandardError = $true
$startInfo.WorkingDirectory = $AppDirectory
$server = [System.Diagnostics.Process]::Start($startInfo)
$stdoutTask = $server.StandardOutput.ReadToEndAsync()
$stderrTask = $server.StandardError.ReadToEndAsync()
try {
    $ready = $false
    for ($attempt = 0; $attempt -lt 100; $attempt++) {
        if ($server.HasExited) {
            throw "Server exited early with code $($server.ExitCode). See $DataDirectory\stderr.log"
        }
        try {
            $health = Invoke-WebRequest -Uri "$base/health/ready" -UseBasicParsing -TimeoutSec 1
            if ($health.StatusCode -eq 200) { $ready = $true; break }
        }
        catch { Start-Sleep -Milliseconds 100 }
    }
    if (-not $ready) { throw 'Server was not ready within 10 seconds.' }

    $DatabasePath = Join-Path $AppDirectory 'jxc.db'
    if (-not (Test-Path $DatabasePath)) {
        throw "Default SQLite database was not created beside the executable: $DatabasePath"
    }

    $html = Invoke-WebRequest -Uri "$base/" -UseBasicParsing -TimeoutSec 5
    if ($html.StatusCode -ne 200 -or $html.Content -notmatch '<html') {
        throw 'Embedded Web root did not return HTML.'
    }
    $spa = Invoke-WebRequest -Uri "$base/products" -UseBasicParsing -TimeoutSec 5
    if ($spa.StatusCode -ne 200 -or $spa.Content -notmatch '<html') {
        throw 'SPA fallback did not return HTML.'
    }

    $session = [Microsoft.PowerShell.Commands.WebRequestSession]::new()
    $loginBody = @{ username = 'admin'; password = $Password } | ConvertTo-Json
    try {
        $null = Invoke-WebRequest -Uri "$base/api/auth/login" -Method Post -WebSession $session `
            -ContentType 'application/json' -Body $loginBody -UseBasicParsing -TimeoutSec 5
    }
    catch {
        $response = $_.Exception.Response
        if ($response) { Write-Host "Login HTTP status: $([int]$response.StatusCode)" }
        if ($_.ErrorDetails) { Write-Host "Login response: $($_.ErrorDetails.Message)" }
        throw
    }
    $permissions = Invoke-RestMethod -Uri "$base/api/auth/permissions" -WebSession $session -TimeoutSec 5
    if (-not $permissions.data.manage_master_data) { throw 'Admin permissions are incorrect.' }

    $productBody = @{
        sku = 'SMOKE-001'
        name = 'Smoke product'
        specification = $null
        unit = 'piece'
    } | ConvertTo-Json
    $product = Invoke-RestMethod -Uri "$base/api/products" -Method Post -WebSession $session `
        -Headers @{ 'Idempotency-Key' = 'smoke-product-001' } `
        -ContentType 'application/json' -Body $productBody -TimeoutSec 5
    if ($product.data.sku -ne 'SMOKE-001') { throw 'Product creation response is incorrect.' }

    $settings = Invoke-RestMethod -Uri "$base/api/settings" -WebSession $session -TimeoutSec 5
    # 默认目录随功能扩展（当前 9 项：计价/冻结/盘盈/效期/扩展开关/编号规则×2/打印/时区），
    # 断言用下限而非精确值，避免新增设置误报为“未初始化”。
    if (@($settings.data).Count -lt 9) { throw 'Default system settings were not seeded.' }
    $dictionaries = Invoke-RestMethod -Uri "$base/api/dictionaries" -WebSession $session -TimeoutSec 5
    if (@($dictionaries.data).Count -ne 19) { throw 'Default dictionaries were not seeded.' }
    $foodExtension = Invoke-RestMethod -Uri "$base/api/foundation/food-extension" -WebSession $session -TimeoutSec 5
    if ($foodExtension.data.enabled) { throw 'Food extension must be disabled by default.' }

    $departmentBody = @{
        code = 'SMOKE-DEPT'
        name = 'Smoke department'
        parent_id = $null
        active = $true
    } | ConvertTo-Json
    $department = Invoke-RestMethod -Uri "$base/api/departments" -Method Post -WebSession $session `
        -Headers @{ 'Idempotency-Key' = 'smoke-department-001' } `
        -ContentType 'application/json' -Body $departmentBody -TimeoutSec 5
    $replayedDepartment = Invoke-RestMethod -Uri "$base/api/departments" -Method Post -WebSession $session `
        -Headers @{ 'Idempotency-Key' = 'smoke-department-001' } `
        -ContentType 'application/json' -Body $departmentBody -TimeoutSec 5
    if ($department.data.id -ne $replayedDepartment.data.id) {
        throw 'Department idempotency replay returned a different entity.'
    }

    $newPassword = 'new-smoke-test-password'
    $passwordBody = @{ current_password = $Password; new_password = $newPassword } | ConvertTo-Json
    $null = Invoke-RestMethod -Uri "$base/api/auth/password" -Method Post -WebSession $session `
        -ContentType 'application/json' -Body $passwordBody -TimeoutSec 5
    $oldLoginRejected = $false
    try {
        $null = Invoke-WebRequest -Uri "$base/api/auth/login" -Method Post `
            -ContentType 'application/json' -Body (@{ username = 'admin'; password = $Password } | ConvertTo-Json) `
            -UseBasicParsing -TimeoutSec 5
    }
    catch { $oldLoginRejected = $true }
    if (-not $oldLoginRejected) { throw 'Old password still works after password change.' }
    $newSession = [Microsoft.PowerShell.Commands.WebRequestSession]::new()
    $null = Invoke-RestMethod -Uri "$base/api/auth/login" -Method Post -WebSession $newSession `
        -ContentType 'application/json' -Body (@{ username = 'admin'; password = $newPassword } | ConvertTo-Json) -TimeoutSec 5
    $null = Invoke-RestMethod -Uri "$base/api/auth/me" -WebSession $newSession -TimeoutSec 5

    $backupPath = Join-Path $DataDirectory 'hot-backup.db'
    & $TestBinary backup --database $DatabasePath --output $backupPath
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $backupPath) -or (Get-Item $backupPath).Length -le 0) {
        throw 'SQLite hot backup failed.'
    }

    Write-Host "SQLite single-binary smoke test passed. Database: $DatabasePath"
}
finally {
    if (-not $server.HasExited) {
        Stop-Process -Id $server.Id -Force
        $server.WaitForExit()
    }
    [System.IO.File]::WriteAllText((Join-Path $DataDirectory 'stdout.log'), $stdoutTask.Result)
    [System.IO.File]::WriteAllText((Join-Path $DataDirectory 'stderr.log'), $stderrTask.Result)
}
