@echo off
chcp 65001 >nul
setlocal EnableExtensions

set "FOUND=0"

echo 正在停止 3100 端口上的 JXC 开发服务...
for /f "tokens=5" %%P in ('netstat -ano ^| findstr /C:":3100" ^| findstr /C:"LISTENING"') do (
    tasklist /FI "PID eq %%P" /NH 2>nul | findstr /I /C:"jxc-server.exe" >nul
    if not errorlevel 1 (
        taskkill /PID %%P /F >nul 2>&1
        if not errorlevel 1 (
            echo 已停止进程 %%P。
            set "FOUND=1"
        )
    )
)

if "%FOUND%"=="0" (
    echo 未发现运行中的 JXC 开发服务。
    exit /b 0
)

echo.
echo [完成] 开发服务已停止，正式服务未受影响。
exit /b 0
