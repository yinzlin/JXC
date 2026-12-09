# Windows 单机生产部署

适用版本：Windows 10/11 x86_64。生产数据只使用 SQLite，不需要 PostgreSQL、Redis、Docker 或 Node.js。JXC 应用是单二进制 `jxc-server.exe`，Dioxus 前端已嵌入其中；生产发布包同时携带 `caddy.exe` 和许可证，用于提供 HTTPS。

## 1. 架构与访问入口

```text
本机浏览器 ── HTTPS localhost ─────────┐
局域网客户端 ── HTTPS LAN-IP ──────────┼── Caddy :443 ── 127.0.0.1:3000 ── jxc-server.exe
公网用户 ────── HTTPS 域名 ────────────┘                         │
                                                          exe 同目录 jxc.db
```

- JXC 后端只监听 `127.0.0.1:3000`，不要直接开放到局域网或公网。
- 本机和局域网地址使用 Caddy 内部 CA；公网域名使用公共 CA。
- 局域网 IP 证书不会被普通客户端默认信任。需要把生产机的 `C:\Caddy\Data\caddy\pki\authorities\local\root.crt` 安全分发到每个客户端并导入“受信任的根证书颁发机构”。不愿管理客户端证书时，局域网也应使用已备案域名，或改用受信任证书。
- 公网域名必须解析到服务器公网 IP，云安全组放行 TCP 80/443；80 用于 ACME 校验与 HTTP 跳转。
- 所有入口统一使用 HTTPS，`COOKIE_SECURE=true`，因此不要通过 HTTP 直接访问 3000 端口登录。

## 2. 安装前准备

1. 解压发布包到非网络共享目录，确认其中包含 `jxc-server.exe`、`caddy.exe`、`CADDY-LICENSE.txt` 和 `manifest.json`。默认无需提前安装 Caddy。
2. 按 `manifest.json` 中的 SHA-256 校验应用与 Caddy 二进制。
3. 以管理员身份打开 PowerShell，确认应用端口、Caddy 的 80/443 未被占用。
4. 准备至少 12 位、唯一的管理员初始密码。不要将密码写入聊天、脚本仓库或命令历史。

## 3. 首次安装

在发布包目录执行：

```powershell
$password = Read-Host 'Initial admin password' -AsSecureString
$plain = [System.Net.NetworkCredential]::new('', $password).Password
.\install-production.ps1 `
    -Binary .\jxc-server.exe `
    -InstallRoot C:\JXC `
    -Domain erp.example.com `
    -LanIp 192.168.1.20 `
    -AdminPassword $plain
Remove-Variable plain, password
```

只使用其中一种入口时，可省略 `-Domain` 或 `-LanIp`。`https://localhost` 和 `https://127.0.0.1` 始终会配置。

安装器优先使用发布包内的 `caddy.exe`，将其复制到 `C:\JXC\caddy.exe`，并让任务计划和看门狗使用该路径。如需强制使用系统安装版，可追加 `-CaddyBinary 'C:\Program Files\Caddy\caddy.exe'`；含空格路径必须加引号。

安装脚本会：

1. 创建 `C:\JXC`、`backups`、`logs` 目录；使用包内 Caddy 时同时安装 `caddy.exe` 与 `CADDY-LICENSE.txt`，并限制 `.env` 的 ACL。
2. 写入监听回环地址、HTTPS Cookie 和初始化配置。
3. 注册 `JXCApp` 开机任务，每分钟自动重启异常退出的进程；`JXCWatchdog` 每分钟检查应用与 Caddy 的实际进程，并在缺失时请求启动。
4. 注册 `JXCBackup` 每日备份任务和 `JXCLogCleanup` 日志清理任务。
5. 生成并校验 Caddyfile，注册 `Caddy` 开机任务，仅对 Caddy 程序放行 80/443。
6. 将 Caddy 本地根证书导入本机受信任根证书存储。
7. 启动应用、等待 `/health/ready` 成功，并立即创建第一份备份。

## 4. 首次登录验收

1. 本机访问 `https://localhost`，确认证书受信任且首页正常。
2. 使用安装时设置的管理员密码登录，进入“安全设置”。
3. 修改为新的强密码。修改成功后所有会话退出，旧密码必须无法登录。若由管理员执行 `migrate-and-rotate.ps1` 迁移旧库，初始密码位于 `C:\JXC\initial-credentials.txt`；完成修改后立即删除该文件。
4. 局域网另一台设备导入根证书后访问 `https://<LAN-IP>`。
5. 公网访问 `https://<域名>`，确认公共证书有效、HTTP 自动跳转 HTTPS。
6. 分别检查三个入口的 `/health/live` 和 `/health/ready`。

验收命令：

```powershell
Invoke-WebRequest https://localhost/health/ready -UseBasicParsing
Invoke-WebRequest https://127.0.0.1/health/ready -UseBasicParsing
Invoke-WebRequest https://192.168.1.20/health/ready -UseBasicParsing
Invoke-WebRequest https://erp.example.com/health/ready -UseBasicParsing
Get-ScheduledTask JXCApp,JXCBackup,JXCLogCleanup,JXCWatchdog,Caddy
Get-ChildItem C:\JXC\backups
Get-Content C:\JXC\logs\app.log -Tail 50
```

## 5. 备份与恢复

在线备份无需停止应用，包含 WAL 中已提交的数据，并在命令内执行源库和备份文件的 `quick_check`：

```powershell
C:\JXC\jxc-server.exe backup --output C:\JXC\backups\manual.db
C:\JXC\backup-database.ps1 -InstallRoot C:\JXC
```

每日备份文件为 `backups\jxc-yyyyMMddHHmmss.db`，同名前缀 `.json` 记录大小和 SHA-256。默认保留 30 天，磁盘少于 2 GB 时备份失败并写日志。

恢复演练只操作隔离副本，不覆盖生产库：

```powershell
.\test-restore.ps1 -Backup C:\JXC\backups\jxc-20261129020000.db -ExpectedSha256 '<manifest中的SHA256>'
```

真实灾难恢复：停止 `JXCApp`，保留当前生产库作为事故证据，将选定的备份复制为 `C:\JXC\jxc.db`，删除旧的同名 `-wal`、`-shm` 文件，执行隔离恢复演练后启动任务并验收。备份文件包含密码哈希和业务数据，必须限制 ACL、加密异地保存，不能随发布包公开分发。

### 旧数据库迁移与初始密码轮换

`migrate-and-rotate.ps1` 用于把旧目录中的 SQLite 数据库在线备份到隔离目录，在仅回环监听的临时实例中轮换默认密码，再通过安装脚本的 `-ExistingDatabase` 参数部署。迁移脚本不会开放网络入口；生成的凭据文件仅授予当前用户、Administrators 和 SYSTEM。

```powershell
.\migrate-and-rotate.ps1 -Binary .\jxc-server.exe -SourceDatabase .\old\jxc.db
# 按输出路径，将迁移后的数据库传给 install-production.ps1 -ExistingDatabase
```

## 6. 升级

升级前确保已有一份通过恢复演练的备份。执行同一安装脚本并传入新 exe 即可：

```powershell
.\install-production.ps1 -Binary .\jxc-server.exe -InstallRoot C:\JXC `
    -Domain erp.example.com -LanIp 192.168.1.20
```

默认使用新发布包内的 Caddy；如需继续使用系统安装版，可显式追加 `-CaddyBinary 'C:\Program Files\Caddy\caddy.exe'`。脚本先停止旧进程，使用旧 exe 创建 `pre-upgrade-*.db`，再替换二进制、重建任务并验收就绪。已有数据库的密码不会被 `BOOTSTRAP_ADMIN_PASSWORD` 重置。升级失败时停止任务，恢复旧 exe 和升级前备份，再启动并验收。不要自动执行破坏性反向迁移。

### 6.1 同机开发发布的批处理入口

以下 `.cmd` 文件位于源码工作区的 `scripts` 目录，不包含在运行发布包中。在 `E:\JXC` 执行：

```powershell
# 开发构建与启停
.\scripts\dev-build.cmd
.\scripts\dev-start.cmd
.\scripts\dev-stop.cmd

# 生成发布包
.\scripts\release-package.cmd 0.1.3

# 以管理员身份更新当前正式服务
.\scripts\prod-update.cmd "E:\JXC\target\release\jxc-windows-single-0.1.3"

# 状态、手动备份与隔离恢复演练
.\scripts\prod-status.cmd
.\scripts\prod-backup.cmd
.\scripts\prod-test-restore.cmd "C:\JXC\backups\manual-实际时间戳.db" "<对应sha256.txt中的值>"
```

`prod-update.cmd` 默认使用安装目录 `C:\JXC`、局域网 IP `192.168.1.134` 和系统 Caddy，与当前机器配置一致；部署参数变化时按 `prod-update.cmd <发布包目录> [安装目录] [局域网IP] [Caddy路径]` 覆盖。更新前会自动备份数据库和当前程序，恢复演练只操作隔离副本。开发批处理默认使用 3100 端口和 `E:\JXC\.dev-data\jxc-v2-dev.db`（可用 `JXC_DEV_DB` 覆盖），不会更新 `C:\JXC` 的正式服务；旧版 `jxc-dev.db` 不会被自动迁移或修改。

## 7. 巡检与故障处理

- 每日：任务状态、三个 HTTPS 就绪入口、应用错误日志、备份文件与清单、Caddy 日志、磁盘余量。
- 每周：随机执行一次隔离恢复演练；检查证书到期、ACL、防火墙和公网暴露面。
- 每月：检查 Windows Update、Caddy 版本和数据库增长趋势。
- 应用无法启动：直接运行 `C:\JXC\jxc-server.exe` 查看控制台错误；检查 `jxc.db` 是否被其他进程占用、目录写入权限、3000 端口。
- HTTPS 不可用：检查 Caddy 任务、`C:\Caddy\Logs\caddy.log`、域名解析、80/443 端口和云安全组。
- 备份失败：检查磁盘空间和 `C:\JXC\logs\backup.log`，不要删除失败残留后盲目重试覆盖生产库。
- 本方案是单机高可用运维基线，不提供 SQLite 多主、跨机容灾或自动故障转移；需要这些能力时迁移到 PostgreSQL 服务端形态。
