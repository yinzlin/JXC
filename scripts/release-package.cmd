@echo off
chcp 65001 >nul
setlocal EnableExtensions

for %%I in ("%~dp0..") do set "ROOT=%%~fI"
set "CADDY_BINARY=C:\Program Files\Caddy\caddy.exe"
set "VERSION=%~1"
set "OUTPUT_DIR=%~2"

if not defined VERSION (
    for /f "delims=" %%V in ('powershell -NoProfile -Command "Get-Date -Format yyyyMMdd-HHmmss"') do set "VERSION=%%V"
)

if not exist "%CADDY_BINARY%" (
    echo [错误] 未找到 Caddy：%CADDY_BINARY%
    pause
    exit /b 1
)

pushd "%ROOT%" || exit /b 1
echo 正在生成发布包，版本：%VERSION
echo 完整构建和冒烟测试可能需要数分钟。
echo.

if defined OUTPUT_DIR (
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%ROOT%\scripts\package-windows-single.ps1" -Version "%VERSION%" -CaddyBinary "%CADDY_BINARY%" -OutputDirectory "%OUTPUT_DIR%"
) else (
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%ROOT%\scripts\package-windows-single.ps1" -Version "%VERSION%" -CaddyBinary "%CADDY_BINARY%"
)
set "RESULT=%ERRORLEVEL%"
popd

if not "%RESULT%"=="0" (
    echo.
    echo [失败] 发布包生成失败，错误码：%RESULT%
    pause
    exit /b %RESULT%
)

if not defined OUTPUT_DIR set "OUTPUT_DIR=%ROOT%\target\release\jxc-windows-single-%VERSION%"
echo.
echo [完成] 发布包目录：%OUTPUT_DIR%
exit /b 0
