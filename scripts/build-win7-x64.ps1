[CmdletBinding()]
param(
    [switch]$Release,
    [string]$WebDist = $env:JXC_WEB_DIST
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-win7-windows-msvc'
$toolchain = 'nightly-x86_64-pc-windows-msvc'

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (-not (Test-Path $vswhere)) {
    throw '未找到 vswhere。请安装带“使用 C++ 的桌面开发”组件的 Visual Studio。'
}
$vsPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vsPath) {
    throw '未找到 MSVC C++ 工具集。'
}
$devShell = Join-Path $vsPath 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll'
Import-Module $devShell
Enter-VsDevShell -VsInstallPath $vsPath -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64' | Out-Null

if (-not (Get-Command link.exe -ErrorAction SilentlyContinue)) {
    throw 'MSVC link.exe 不在开发环境 PATH 中。'
}
if (-not (Test-Path (Join-Path $root 'crates\web\index.html'))) {
    throw 'Web 源码缺失。'
}
if (-not $WebDist) {
    $WebDist = Join-Path $root 'target/dx/jxc-web/release/web/public'
}
if (-not (Test-Path (Join-Path $WebDist 'index.html'))) {
    throw "未找到内嵌 Web 产物：$WebDist。请先执行 dx build --platform web --release，或用 -WebDist 指定目录。"
}

Push-Location $root
try {
    $env:JXC_WEB_DIST = $WebDist
    $env:CARGO_TARGET_X86_64_WIN7_WINDOWS_MSVC_LINKER = 'link.exe'
    # Win7 target is Tier 3 and has no prebuilt std. Static CRT avoids requiring
    # VC++ Redistributable and UCRT installation on the deployment machine.
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    $profileArgs = @()
    $binaryProfile = 'debug'
    if ($Release) {
        $profileArgs += '--release'
        $binaryProfile = 'release'
    }

    & cargo +$toolchain build -p jxc-server --no-default-features `
        --features sqlite,embedded-web --target $target -Z build-std @profileArgs
    if ($LASTEXITCODE -ne 0) { throw 'Win7 target 构建失败。' }

    $binary = Join-Path $root "target\$target\$binaryProfile\jxc-server.exe"
    if (-not (Test-Path $binary)) { throw "未找到产物：$binary" }
    $hash = (Get-FileHash $binary -Algorithm SHA256).Hash
    Write-Host "Win7 x64 binary: $binary"
    Write-Host "SHA256: $hash"
    Write-Host '注意：编译和 PE 依赖检查不能替代 Windows 7 SP1 实机启动、登录、入库、出库与重启验收。'
}
finally {
    Pop-Location
}
