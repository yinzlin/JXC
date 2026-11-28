[CmdletBinding()]

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'target/dx/jxc-web/release/web/public'
$manifest = Join-Path $root 'crates/server/Cargo.toml'

if (-not (Get-Command dx -ErrorAction SilentlyContinue)) {
    throw '未找到 dx。请先安装 dioxus-cli 0.7.10。'
}

Push-Location $root
try {
    Write-Host 'Building Dioxus Web...'
    & dx build --platform web --release --package jxc-web
    if ($LASTEXITCODE -ne 0) { throw 'Dioxus Web 构建失败。' }
    if (-not (Test-Path (Join-Path $dist 'index.html'))) {
        throw "未找到 Web 入口：$dist/index.html"
    }

    Write-Host 'Building Windows single binary...'
    & cargo build --release --locked --manifest-path $manifest `
        --no-default-features --features sqlite,embedded-web
    if ($LASTEXITCODE -ne 0) { throw 'jxc-server 构建失败。' }

    $binary = Join-Path $root 'target/release/jxc-server.exe'
    if (-not (Test-Path $binary)) { throw "未找到构建产物：$binary" }
    Write-Host "Single binary ready: $binary"
}
finally {
    Pop-Location
}
