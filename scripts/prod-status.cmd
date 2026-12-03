@echo off
chcp 65001 >nul
setlocal EnableExtensions

set "INSTALL_ROOT=%~1"
set "LAN_IP=%~2"
if not defined INSTALL_ROOT set "INSTALL_ROOT=C:\JXC"
if not defined LAN_IP set "LAN_IP=192.168.1.134"

echo ===== JXC 正式服务状态 =====
echo.
echo [计划任务]
powershell.exe -NoProfile -Command "Get-ScheduledTask -TaskName JXCApp,Caddy,JXCBackup,JXCLogCleanup,JXCWatchdog -ErrorAction SilentlyContinue | Select-Object TaskName,State | Format-Table -AutoSize"

echo [健康检查]
powershell.exe -NoProfile -Command "try { $r = Invoke-WebRequest 'https://localhost/health/ready' -UseBasicParsing -TimeoutSec 10; 'localhost: ' + $r.StatusCode } catch { 'localhost: 失败 - ' + $_.Exception.Message; exit 1 }"
if errorlevel 1 set "FAILED=1"

powershell.exe -NoProfile -Command "try { $r = Invoke-WebRequest ('https://' + $env:LAN_IP + '/health/ready') -UseBasicParsing -TimeoutSec 10; ($env:LAN_IP + ': ' + $r.StatusCode) } catch { ($env:LAN_IP + ': 失败 - ' + $_.Exception.Message); exit 1 }"
if errorlevel 1 set "FAILED=1"
set "LAN_IP=%LAN_IP%"

echo.
echo [正式文件]
if exist "%INSTALL_ROOT%\jxc-server.exe" dir "%INSTALL_ROOT%\jxc-server.exe" | findstr /I /C:"jxc-server.exe"
if exist "%INSTALL_ROOT%\jxc.db" dir "%INSTALL_ROOT%\jxc.db" | findstr /I /C:"jxc.db"

echo.
echo [最近备份]
if exist "%INSTALL_ROOT%\backups" (
    dir /b /o-d "%INSTALL_ROOT%\backups\*.db" 2>nul | more +0
) else (
    echo 未找到备份目录。
)

echo.
echo [最近应用日志]
if exist "%INSTALL_ROOT%\logs\app.log" (
    powershell.exe -NoProfile -Command "Get-Content -LiteralPath (Join-Path $env:INSTALL_ROOT 'logs\app.log') -Tail 30 -Encoding UTF8"
) else (
    echo 未找到应用日志。
)
set "INSTALL_ROOT=%INSTALL_ROOT%"

if defined FAILED (
    echo.
    echo [提醒] 至少一个健康检查失败，请检查上方信息。
    exit /b 1
)

echo.
echo [完成] 健康检查通过。
exit /b 0
