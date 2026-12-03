@echo off
chcp 65001 >nul
setlocal EnableExtensions

for %%I in ("%~dp0..") do set "ROOT=%%~fI"
set "BINARY=%ROOT%\target\debug\jxc-server.exe"
set "DEV_DB=%ROOT%\.dev-data\jxc-dev.db"

if not exist "%BINARY%" (
    echo [错误] 未找到开发后端，请先运行 dev-build.cmd。
    pause
    exit /b 1
)

if not exist "%DEV_DB%" (
    echo [错误] 未找到开发数据库：%DEV_DB%
    echo 为避免误建空库，本脚本不会自动初始化数据库。
    pause
    exit /b 1
)

pushd "%ROOT%" || exit /b 1

set "JXC_PROFILE=windows-single"
set "HOST=127.0.0.1"
set "PORT=3100"
set "SQLITE_PATH=%DEV_DB%"
set "WEB_MODE=embedded"
set "RATE_LIMIT_MODE=local"
set "RUN_MIGRATIONS=true"
set "MIGRATE_ONLY=false"
set "FRONTEND_ORIGIN=http://127.0.0.1:3100"
set "COOKIE_SECURE=false"

echo 开发服务正在启动...
echo 地址：http://127.0.0.1:3100
echo 数据库：%DEV_DB%
echo 按 Ctrl+C 停止服务。
echo.

"%BINARY%"
set "RESULT=%ERRORLEVEL%"
popd

if not "%RESULT%"=="0" (
    echo.
    echo [失败] 开发服务已退出，错误码：%RESULT%
    pause
    exit /b %RESULT%
)

exit /b 0
