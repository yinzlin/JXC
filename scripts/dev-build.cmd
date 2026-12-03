@echo off
chcp 65001 >nul
setlocal EnableExtensions

for %%I in ("%~dp0..") do set "ROOT=%%~fI"
set "WEB_DIST=%ROOT%\target\dx\jxc-web\release\web\public"

pushd "%ROOT%" || exit /b 1

where dx >nul 2>&1
if errorlevel 1 (
    echo [错误] 未找到 dx，请先安装 Dioxus CLI 0.7.10。
    popd
    pause
    exit /b 1
)

where cargo >nul 2>&1
if errorlevel 1 (
    echo [错误] 未找到 cargo，请先安装 Rust。
    popd
    pause
    exit /b 1
)

echo 正在停止旧的开发服务...
call "%~dp0dev-stop.cmd"
if errorlevel 1 goto failed

echo [1/2] 构建前端...
dx build --platform web --release --package jxc-web
if errorlevel 1 goto failed

set "JXC_WEB_DIST=%WEB_DIST%"
echo [2/2] 构建开发后端...
cargo build -p jxc-server --no-default-features --features sqlite,embedded-web --locked
if errorlevel 1 goto failed

echo.
echo [完成] 开发版本已构建：%ROOT%\target\debug\jxc-server.exe
popd
exit /b 0

:failed
popd
echo.
echo [失败] 构建未完成，请检查上方错误。
pause
exit /b 1
