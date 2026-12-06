[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Binary
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path $Binary)) { throw "二进制不存在：$Binary" }

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vsPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$devShell = Join-Path $vsPath 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll'
Import-Module $devShell
Enter-VsDevShell -VsInstallPath $vsPath -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64' | Out-Null

$report = & dumpbin /imports $binary | Out-String
$report | Write-Output

# This list is a triage aid, not an OS compatibility proof. Every hit must be
# checked against the minimum supported client and the actual delay-load path.
$knownNewerApis = @(
    'GetSystemTimePreciseAsFileTime',
    'WaitOnAddress',
    'WakeByAddressSingle',
    'WakeByAddressAll',
    'SetThreadDescription',
    'GetThreadDescription',
    'CompareObjectHandles',
    'CreateFile2',
    'GetLogicalProcessorInformationEx'
)
$hits = foreach ($api in $knownNewerApis) {
    if ($report -match "(?m)^\s*[0-9A-Fa-f]+\s+$([regex]::Escape($api))\s*$") { $api }
}
if ($hits) {
    Write-Warning "发现需人工确认版本的 API：$($hits -join ', ')"
    exit 2
}

Write-Host '未命中内置的 Win8+ 常见 API 黑名单；仍需人工检查完整导入表，并在 Windows 7 SP1 x64 实机验收。'
Write-Host '静态 CRT 构建不应依赖 VCRUNTIME140.dll 或 api-ms-win-crt-*.dll；若存在，说明未使用 build-win7-x64.ps1 的 RUSTFLAGS。'
