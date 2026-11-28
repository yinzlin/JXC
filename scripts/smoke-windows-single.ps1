[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Binary,
    [string]$Password = 'smoke-test-password',
    [string]$DataDirectory
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path $Binary)) { throw "二进制不存在：$Binary" }
if ([string]::IsNullOrWhiteSpace($DataDirectory)) {
    $DataDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ("jxc-smoke-" + [guid]::NewGuid().ToString('N'))
}
New-Item -ItemType Directory -Path $DataDirectory -Force | Out-Null

$listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
$listener.Start()
$port = ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port
$listener.Stop()
$base = "http://127.0.0.1:$port"

$env:JXC_PROFILE = 'windows-single'
$env:WEB_MODE = 'embedded'
$env:RATE_LIMIT_MODE = 'local'
$env:SQLITE_PATH = Join-Path $DataDirectory 'jxc.db'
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
$startInfo.FileName = (Resolve-Path $Binary).Path
$startInfo.UseShellExecute = $false
$startInfo.RedirectStandardOutput = $true
$startInfo.RedirectStandardError = $true
$startInfo.WorkingDirectory = Split-Path -Parent (Resolve-Path $Binary).Path
$server = [System.Diagnostics.Process]::Start($startInfo)
$stdoutTask = $server.StandardOutput.ReadToEndAsync()
$stderrTask = $server.StandardError.ReadToEndAsync()
try {
    $ready = $false
    for ($attempt = 0; $attempt -lt 100; $attempt++) {
        if ($server.HasExited) {
            throw "服务提前退出，退出码：$($server.ExitCode)。日志：$DataDirectory\stderr.log"
        }
        try {
            $health = Invoke-WebRequest -Uri "$base/health/ready" -UseBasicParsing -TimeoutSec 1
            if ($health.StatusCode -eq 200) { $ready = $true; break }
        }
        catch { Start-Sleep -Milliseconds 100 }
    }
    if (-not $ready) { throw '服务在 10 秒内未就绪。' }

    $html = Invoke-WebRequest -Uri "$base/" -UseBasicParsing -TimeoutSec 5
    if ($html.StatusCode -ne 200 -or $html.Content -notmatch '<html') {
        throw '内嵌 Web 首页未返回 HTML。'
    }
    $spa = Invoke-WebRequest -Uri "$base/products" -UseBasicParsing -TimeoutSec 5
    if ($spa.StatusCode -ne 200 -or $spa.Content -notmatch '<html') {
        throw 'SPA fallback 未返回 HTML。'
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
    if (-not $permissions.data.manage_master_data) { throw '管理员权限不正确。' }

    $productBody = @{
        sku = 'SMOKE-001'
        name = '单机冒烟商品'
        specification = $null
        unit = '件'
        metadata = @{}
    } | ConvertTo-Json
    $product = Invoke-RestMethod -Uri "$base/api/products" -Method Post -WebSession $session `
        -Headers @{ 'Idempotency-Key' = 'smoke-product-001' } `
        -ContentType 'application/json' -Body $productBody -TimeoutSec 5
    if ($product.data.sku -ne 'SMOKE-001') { throw '商品创建响应不正确。' }

    Write-Host "SQLite single-binary smoke test passed. Data: $DataDirectory"
}
finally {
    if (-not $server.HasExited) {
        Stop-Process -Id $server.Id -Force
        $server.WaitForExit()
    }
    [System.IO.File]::WriteAllText((Join-Path $DataDirectory 'stdout.log'), $stdoutTask.Result)
    [System.IO.File]::WriteAllText((Join-Path $DataDirectory 'stderr.log'), $stderrTask.Result)
}
