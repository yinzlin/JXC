@echo off
chcp 65001 >nul
setlocal EnableExtensions

set "BACKUP_FILE=%~1"
set "EXPECTED_SHA256=%~2"
set "INSTALL_ROOT=%~3"
if not defined INSTALL_ROOT set "INSTALL_ROOT=C:\JXC"

if not defined BACKUP_FILE (
    echo 用法：prod-test-restore.cmd ^<备份数据库路径^> [期望SHA256] [安装目录]
    pause
    exit /b 1
)

if not exist "%BACKUP_FILE%" (
    echo [错误] 未找到备份数据库：%BACKUP_FILE%
    pause
    exit /b 1
)

if not exist "%INSTALL_ROOT%\test-restore.ps1" (
    echo [错误] 未找到恢复演练脚本：%INSTALL_ROOT%\test-restore.ps1
    pause
    exit /b 1
)

net session >nul 2>&1
if errorlevel 1 (
    echo [错误] 请以管理员身份运行本脚本。
    pause
    exit /b 1
)

echo 正在隔离副本中执行恢复演练，不会覆盖正式数据库。
if defined EXPECTED_SHA256 (
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%INSTALL_ROOT%\test-restore.ps1" -Backup "%BACKUP_FILE%" -InstallRoot "%INSTALL_ROOT%" -ExpectedSha256 "%EXPECTED_SHA256%"
) else (
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%INSTALL_ROOT%\test-restore.ps1" -Backup "%BACKUP_FILE%" -InstallRoot "%INSTALL_ROOT%"
)
if errorlevel 1 (
    echo.
    echo [失败] 恢复演练失败，请检查安装目录下的 restore-drills 日志。
    pause
    exit /b 1
)

echo.
echo [完成] 恢复演练通过。
exit /b 0
