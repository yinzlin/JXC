@echo off
chcp 65001 >nul
setlocal EnableExtensions

set "PACKAGE_DIR=%~1"
set "INSTALL_ROOT=%~2"
set "LAN_IP=%~3"
set "CADDY_BINARY=%~4"

if not defined INSTALL_ROOT set "INSTALL_ROOT=C:\JXC"
if not defined LAN_IP set "LAN_IP=192.168.1.134"
if not defined CADDY_BINARY set "CADDY_BINARY=C:\Program Files\Caddy\caddy.exe"

if not defined PACKAGE_DIR (
    echo 用法：prod-update.cmd ^<发布包目录^> [安装目录] [局域网IP] [Caddy路径]
    echo 示例：prod-update.cmd "E:\JXC\target\release\jxc-windows-single-20261130-120000"
    pause
    exit /b 1
)

if not exist "%PACKAGE_DIR%\jxc-server.exe" (
    echo [错误] 发布包中未找到 jxc-server.exe：%PACKAGE_DIR%
    pause
    exit /b 1
)

if not exist "%PACKAGE_DIR%\install-production.ps1" (
    echo [错误] 发布包中未找到 install-production.ps1：%PACKAGE_DIR
    pause
    exit /b 1
)

if not exist "%CADDY_BINARY%" (
    echo [错误] 未找到 Caddy：%CADDY_BINARY%
    pause
    exit /b 1
)

net session >nul 2>&1
if errorlevel 1 (
    echo [错误] 请以管理员身份运行本脚本。
    pause
    exit /b 1
)

echo.
echo 正式更新前将自动备份数据库和当前程序。
call "%~dp0prod-backup.cmd" "%INSTALL_ROOT%"
if errorlevel 1 exit /b 1

echo.
echo 正在更新正式服务...
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%PACKAGE_DIR%\install-production.ps1" -Binary "%PACKAGE_DIR%\jxc-server.exe" -InstallRoot "%INSTALL_ROOT%" -LanIp "%LAN_IP%" -CaddyBinary "%CADDY_BINARY%"
if errorlevel 1 (
    echo.
    echo [失败] 正式更新失败。不要继续覆盖数据库，请检查日志并按发布包说明回滚。
    pause
    exit /b 1
)

echo.
echo [完成] 正式服务更新成功。
echo 本机访问：https://localhost
echo 局域网访问：https://%LAN_IP%
exit /b 0
