[CmdletBinding()]

# 默认对 PowerShell 自身的错误保持 Stop，但外部命令（dx/cargo）会向 stderr
# 写正常进度与警告；PowerShell 5.1 在 Stop 下会把这些 native stderr 误判为
# 终止错误，导致构建实际成功却报失败。Invoke-Native 在调用期间临时降级为
# Continue，并始终以 $LASTEXITCODE 判定成功与否。
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'target/dx/jxc-web/release/web/public'
$manifest = Join-Path $root 'crates/server/Cargo.toml'

function Invoke-Native {
    param(
        [Parameter(Mandatory)] [string] $File,
        [Parameter(Mandatory)] [string[]] $Arguments
    )
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        & $File @Arguments
        $code = $LASTEXITCODE
    }
    finally {
        $ErrorActionPreference = $previous
    }
    if ($code -ne 0) {
        throw "命令失败（退出码 $code）：$File $($Arguments -join ' ')"
    }
}

if (-not (Get-Command dx -ErrorAction SilentlyContinue)) {
    throw '未找到 dx。请先安装 dioxus-cli 0.7.10。'
}

Push-Location $root
try {
    Write-Host 'Building Dioxus Web...'
    Invoke-Native -File 'dx' -Arguments @('build', '--platform', 'web', '--release', '--package', 'jxc-web')
    if (-not (Test-Path (Join-Path $dist 'index.html'))) {
        throw "未找到 Web 入口：$dist/index.html"
    }

    Write-Host 'Building Windows single binary...'
    Invoke-Native -File 'cargo' -Arguments @(
        'build', '--release', '--locked', '--manifest-path', $manifest,
        '--no-default-features', '--features', 'sqlite,embedded-web'
    )

    $binary = Join-Path $root 'target/release/jxc-server.exe'
    if (-not (Test-Path $binary)) { throw "未找到构建产物：$binary" }
    Write-Host "Single binary ready: $binary"
}
finally {
    Pop-Location
}
