param(
    [string]$InstallRoot = 'C:\JXC',
    [string]$CaddyBinary
)

$ErrorActionPreference = 'Stop'
if ($CaddyBinary) {
    $CaddyBinary = (Resolve-Path -LiteralPath $CaddyBinary).Path
} else {
    $bundledCaddy = Join-Path $InstallRoot 'caddy.exe'
    if (Test-Path -LiteralPath $bundledCaddy) {
        $CaddyBinary = $bundledCaddy
    } elseif (Test-Path -LiteralPath 'C:\Program Files\Caddy\caddy.exe') {
        $CaddyBinary = 'C:\Program Files\Caddy\caddy.exe'
    } else {
        $caddyCommand = Get-Command caddy.exe -ErrorAction SilentlyContinue
        if (-not $caddyCommand) { throw 'Caddy was not found in the install directory or PATH.' }
        $CaddyBinary = $caddyCommand.Source
    }
}
$binary = Join-Path $InstallRoot 'jxc-server.exe'
$process = Get-CimInstance Win32_Process -Filter "Name='jxc-server.exe'" -ErrorAction SilentlyContinue |
    Where-Object { $_.ExecutablePath -eq $binary } | Select-Object -First 1
if (-not $process) {
    $task = Get-ScheduledTask -TaskName 'JXCApp' -ErrorAction SilentlyContinue
    if (-not $task) { throw 'JXCApp scheduled task is missing.' }
    if ($task.State -ne 'Running') {
        Start-ScheduledTask -TaskName 'JXCApp'
        $message = "$(Get-Date -Format o) JXC process missing; requested JXCApp restart."
        [System.IO.File]::AppendAllText((Join-Path $InstallRoot 'logs\watchdog.log'), $message + [Environment]::NewLine, [System.Text.UTF8Encoding]::new($false))
        Write-Host $message
    }
}

$caddyProcess = Get-CimInstance Win32_Process -Filter "Name='caddy.exe'" -ErrorAction SilentlyContinue |
    Where-Object { $_.ExecutablePath -eq $CaddyBinary } | Select-Object -First 1
if (-not $caddyProcess) {
    $caddyTask = Get-ScheduledTask -TaskName 'Caddy' -ErrorAction SilentlyContinue
    if (-not $caddyTask) { throw 'Caddy scheduled task is missing.' }
    if ($caddyTask.State -ne 'Running') {
        Start-ScheduledTask -TaskName 'Caddy'
        $message = "$(Get-Date -Format o) Caddy process missing; requested Caddy restart."
        [System.IO.File]::AppendAllText((Join-Path $InstallRoot 'logs\watchdog.log'), $message + [Environment]::NewLine, [System.Text.UTF8Encoding]::new($false))
        Write-Host $message
    }
}
