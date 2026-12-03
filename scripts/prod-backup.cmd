@echo off
chcp 65001 >nul
setlocal EnableExtensions

set "INSTALL_ROOT=%~1"
if not defined INSTALL_ROOT set "INSTALL_ROOT=C:\JXC"
set "BINARY=%INSTALL_ROOT%\jxc-server.exe"
set "DATABASE=%INSTALL_ROOT%\jxc.db"
set "BACKUP_ROOT=%INSTALL_ROOT%\backups"

if not exist "%BINARY%" (
    echo [错误] 未找到正式程序：%BINARY%
    pause
    exit /b 1
)

if not exist "%DATABASE%" (
    echo [错误] 未找到正式数据库：%DATABASE%
    pause
    exit /b 1
)

if not exist "%BACKUP_ROOT%" mkdir "%BACKUP_ROOT%"
for /f "delims=" %%V in ('powershell -NoProfile -Command "Get-Date -Format yyyyMMdd-HHmmss"') do set "STAMP=%%V"
set "BACKUP_FILE=%BACKUP_ROOT%\manual-%STAMP%.db"
set "EXE_BACKUP=%BACKUP_ROOT%\jxc-server-before-%STAMP%.exe"

echo 正在备份正式数据库...
"%BINARY%" backup --database "%DATABASE%" --output "%BACKUP_FILE%"
if errorlevel 1 (
    echo [错误] 数据库备份失败。
    pause
    exit /b 1
)

echo 正在保存当前正式程序...
copy /y "%BINARY%" "%EXE_BACKUP%" >nul
if errorlevel 1 (
    echo [错误] 正式程序备份失败。
    pause
    exit /b 1
)

set "BACKUP_FILE=%BACKUP_FILE%"
powershell.exe -NoProfile -Command "$hash = Get-FileHash -LiteralPath $env:BACKUP_FILE -Algorithm SHA256; Set-Content -LiteralPath ($env:BACKUP_FILE + '.sha256.txt') -Value $hash.Hash -Encoding ascii"
if errorlevel 1 (
    echo [错误] 备份 SHA-256 清单生成失败。
    pause
    exit /b 1
)

echo.
echo [完成] 数据库备份：%BACKUP_FILE%
echo [完成] 程序备份：%EXE_BACKUP%
echo [完成] SHA-256：%BACKUP_FILE%.sha256.txt
exit /b 0
