# JXC 进销存系统

基于 Rust、Axum、PostgreSQL/SQLite、可选 Redis 和 Dioxus 的模块化单体进销存系统。当前同时保留旧商品/订单兼容链路与 v2 物料/SKU、批次库存、统一库存单据、移动平均成本、预占、调拨盘点、效期通知和主数据审计能力。

## 发布形态与六边形边界

| 形态 | `JXC_PROFILE` | Cargo features | 数据库 | Web | 限流 |
| --- | --- | --- | --- | --- | --- |
| 服务端 | `server` | `postgres,redis`（默认） | PostgreSQL | 独立 Dioxus 服务，也可内嵌 | Redis，连接失败回退本地 |
| Windows 单机 | `windows-single` | `sqlite,embedded-web` | SQLite | 内嵌，SPA fallback | 仅进程内 |

端口位于应用层，数据库仓储/写适配器、迁移、管理员初始化、Outbox 和限流存储位于基础设施层。`crates/server/src/composition.rs` 是唯一组合根，根据启动配置和编译 features 组装依赖；领域层、应用层和 HTTP handler 不直接选择数据库。适配器在进程启动时确定，不支持运行时加载 DLL 热插拔。

### 启动配置

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `JXC_PROFILE` | 服务端构建 `server`；单机二进制 `windows-single` | 单机二进制根据编译 features 自动选择，可显式覆盖 |
| `DATABASE_URL` | 服务端必填 | PostgreSQL 连接串 |
| `DATABASE_MAX_CONNECTIONS` | 服务端 20 / 单机 4 | 数据库连接池上限 |
| `SQLITE_PATH` | `jxc-server.exe` 同目录的 `jxc.db` | 单机数据库路径；父目录自动创建，可显式覆盖 |
| `WEB_MODE` | 服务端 `external` / 单机 `embedded` | `external` 或 `embedded` |
| `RATE_LIMIT_MODE` | 有 Redis URL 时 `redis`，否则 `local` | 单机强制 `local` |
| `RUN_MIGRATIONS` | true | 生产服务端应由独立迁移任务执行 |
| `MIGRATE_ONLY` | false | 迁移后退出 |

完整变量见 `.env.example` 和 [运行与验收手册](docs/operations.md)。管理员密码只用于空库初始化，生产与单机发布必须设置强密码。

- 服务端形态使用 PostgreSQL 作为业务事实来源；Redis 只用于可选跨实例限流。
- Windows 单机形态使用 SQLite 作为唯一业务事实来源，默认在 `jxc-server.exe` 同目录创建 `jxc.db`；Dioxus Web 静态资源编译进 `jxc.exe`，不需要外部数据库和前端服务。
- SQLite 开启外键、WAL、`busy_timeout`，写用例使用 `BEGIN IMMEDIATE`；UUID、UTC 时间、定点数量/金额与 JSON 的映射由基础设施适配器负责。
- 所有业务查询由服务端注入 `tenant_id`，前端不能指定租户。
- v2 库存与成本使用整数定点：数量 `Qty4`（4 位小数）、单价/成本 `Price6`（6 位）、金额 `Money4`（4 位），聚合使用 `i128`；API 以十进制字符串传输。旧商品/价格策略等历史边界仍有 `Decimal` 流转，不能据此宣称全系统均已去 Decimal。
- 新库存链路通过统一单据、库存账本和成本流水记账；旧采购/销售订单经商品→SKU 绑定后也写入 v2 批次台账。
- 当前不包含财务总账与运行时插件；FIFO、个别计价、全月一次加权平均与月结已接入双端账本，BOM、序列号全生命周期、导入批次/冲突回滚及 Web 成本层选择/租户默认与物料覆盖审批均已落地。财务总账、自动成本重算/修复、月结巡检等仍属后续增强。
- Windows 7 SP1 x64 单 exe 核心流程（启动、登录、入库、出库、重启后查询）已于 2026-12-20 经用户确认在外部真机实测通过；正式发布与运维材料面向 Windows 10/11 x64，Win7 原始验收证据（E1–E12）由用户方留存，详见 [Win7 实机验证方案](docs/verification-win7.md)。

## 本地开发

### 环境

- Rust stable 1.94+（workspace 最低 1.94；SQLx 0.9.1 与 Dioxus CLI 0.7.10 均在此工具链验证）
- PostgreSQL 16+
- Redis 7+（可选；不可用时自动回退进程内限流）
- Dioxus CLI 0.7.10

### 启动

```powershell
# 仓库已附带可公开的本机开发 .env；按需修改 DATABASE_URL 和管理员初始化配置。
# 仅在需要从模板重建时，先备份现有 .env，再执行 Copy-Item .env.example .env -Force
$env:RUN_MIGRATIONS='true'
cargo run -p jxc-server
```

另开终端启动前端：

```powershell
cargo install dioxus-cli --version 0.7.10 --locked
Set-Location crates/web
dx serve --platform web --package jxc-web
```

访问 `http://127.0.0.1:8080`。首次启动在空库中创建默认租户和管理员；生产环境必须通过 Compose 的独立 `migrate` 服务执行审核后的迁移。

### Windows 本机开发与发布批处理

Windows 本机开发调试和正式运维优先使用 `scripts` 目录下的 `.cmd` 批处理。开发实例默认使用 3100 端口和 `E:\JXC\.dev-data\jxc-dev.db`，首次启动会自动建库并执行 v2 迁移；可通过环境变量 `JXC_DEV_DB` 指向其他 v2 SQLite 库。旧的 v1 数据库不会被自动升级或修改（需备份并通过 `JXC_DEV_DB` 指向新库）。正式实例使用 3000 端口和 `C:\JXC\jxc.db`，两者不会互相覆盖。

| 命令 | 用途 |
| --- | --- |
| `.\scripts\dev-build.cmd` | 停止旧开发服务，构建 Dioxus 前端和开发后端 |
| `.\scripts\dev-start.cmd` | 使用开发库启动 3100 服务 |
| `.\scripts\dev-stop.cmd` | 停止 3100 开发服务 |
| `.\scripts\release-package.cmd [版本号] [输出目录]` | 构建、冒烟测试并生成正式发布包 |
| `.\scripts\prod-backup.cmd [安装目录]` | 在线备份正式数据库、当前程序和 SHA-256 |
| `.\scripts\prod-update.cmd <发布包目录> [安装目录] [局域网IP] [Caddy路径]` | 备份后更新正式服务，需要管理员权限 |
| `.\scripts\prod-status.cmd [安装目录] [局域网IP]` | 检查计划任务、HTTPS、备份和日志 |
| `.\scripts\prod-test-restore.cmd <备份数据库路径> [期望SHA256] [安装目录]` | 在隔离副本中执行恢复演练，需要管理员权限 |

典型开发流程：

```powershell
.\scripts\dev-build.cmd
.\scripts\dev-start.cmd
# 调试结束后
.\scripts\dev-stop.cmd
```

典型发布流程：

```powershell
.\scripts\release-package.cmd 0.1.3
# 以管理员身份打开 PowerShell，将发布包路径替换为实际路径
.\scripts\prod-update.cmd "E:\JXC\target\release\jxc-windows-single-0.1.3"
.\scripts\prod-status.cmd
```

`prod-update.cmd` 默认面向当前机器的 `C:\JXC`、局域网地址 `192.168.1.134` 和系统 Caddy；部署参数变化时通过可选参数覆盖。更新前会自动备份，但不会自动执行数据库回滚。完整参数、备份和恢复说明见[运行与验收手册](docs/operations.md#23-windows-本机开发与正式运维批处理)。

## Windows 单机版（单文件）

安装 Rust stable 1.94+、Dioxus CLI 0.7.10，并确保 `wasm-bindgen`、`esbuild` 和 `wasm-opt` 可由 Dioxus CLI 调用。然后执行：

```powershell
.\scripts\build-windows-single.ps1
```

产物为 `target\release\jxc-server.exe`。构建脚本先单独 release 构建 Dioxus，再由 `build.rs` 将 HTML/JS/WASM 嵌入后端二进制；仅运行后端时只需分发该 exe，SQLite 文件与日志不是内嵌资源。首次运行会在 exe 同目录创建 `jxc.db`，该目录必须允许当前用户写入。可通过 `JXC_WEB_DIST` 指定其他 Web 产物目录。

该单机二进制未设置 `JXC_PROFILE` 时自动使用 `windows-single`，可直接双击启动；默认数据库为 exe 同目录的 `jxc.db`。以下环境变量仅用于自定义路径、端口和密码。注意不要把包含 `JXC_PROFILE=server` 的 `.env` 放在 exe 同目录。

```powershell
# 默认无需设置 SQLITE_PATH；如需自定义可取消下一行注释
# $env:SQLITE_PATH='D:\JXC\data\jxc.db'
$env:BOOTSTRAP_ADMIN_PASSWORD='replace-with-a-strong-password'
.\target\release\jxc-server.exe
```

访问 `http://127.0.0.1:3000`。单机版不支持多进程共享 SQLite，备份前应停止进程或使用 SQLite 在线备份机制。旧版默认位置 `%LOCALAPPDATA%\JXC\jxc.db` 不会自动迁移；升级前如已有业务数据，应先停止进程，再通过 SQLite 在线备份或完整复制数据库及 `-wal`、`-shm` 文件迁移到新目录。

双击只是启动方式，不等于已完成生产加固。Windows 单机生产发布使用 `scripts\package-windows-single.ps1` 生成包含 `jxc-server.exe`、包内 `caddy.exe`、许可证、部署脚本与 SHA-256 清单的发布包，并按 [Windows 单机生产部署手册](deploy/windows/README.md) 配置任务计划、Caddy HTTPS、在线备份、恢复演练与看门狗。新机器默认无需提前安装 Caddy；如需复用系统安装版，可显式传入 `-CaddyBinary`。

构建后可运行不依赖 PostgreSQL/Redis 的冒烟验证：

```powershell
.\scripts\smoke-windows-single.ps1 -Binary .\target\release\jxc-server.exe
```

## Docker Compose

```powershell
docker compose -f docker/compose.dev.yaml up --build
```

开发入口为 `http://localhost:8080`，API 为 `http://localhost:3000`。生产模板见 [docker/compose.prod.yaml](docker/compose.prod.yaml)，必须提供 `POSTGRES_PASSWORD` 和 `BOOTSTRAP_ADMIN_PASSWORD`。

生产服务运行在 Linux x86_64 容器中；Windows 10/11 可用于原生开发或通过 Docker Desktop/WSL2 运行容器。Windows 7 SP1 x64 单 exe 已按用户确认在外部真机实测通过（见 [Win7 实机验证方案](docs/verification-win7.md)）；此处 Docker/Compose 容器形态仍面向 Linux x86_64，未在 Win7 上验证。普通 `docker compose` 不采用 `deploy.replicas`，启动生产验收栈时需显式指定 `--scale api=2 --scale web=1`；Web 双副本应通过 Swarm/Kubernetes 或前置负载均衡提供，不能把两个绑定同一主机端口的容器直接扩为两份。完整运维边界见 [运行与验收手册](docs/operations.md)。

## 验证

```powershell
# 先构建 Web，all-features 检查需要内嵌资源
Set-Location crates/web
dx build --platform web --release --package jxc-web
Set-Location ..\..
cargo fmt --all -- --check
cargo test -p jxc-domain --test architecture_boundaries -- --test-threads=1
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo check -p jxc-server
cargo check -p jxc-server --no-default-features --features sqlite
cargo check -p jxc-server --no-default-features --features sqlite,embedded-web
```

数据库集成测试默认忽略，必须指向数据库名以 `_test` 结尾的专用库。下方连接串仅为示例，实际凭据通过本地环境变量提供：

```powershell
$env:JXC_INFRA_TEST_DATABASE_URL='postgres://用户:密码@127.0.0.1:5432/jxc_infra_test'
$env:JXC_TEST_DATABASE_URL='postgres://用户:密码@127.0.0.1:5432/jxc_api_test'
# PG 用例会各自重置 public schema，必须串行执行
cargo test -p jxc-infrastructure --no-default-features --features postgres --test postgres -- --ignored --test-threads=1
cargo test -p jxc-server --no-default-features --features postgres --test api_e2e -- --ignored --test-threads=1
```

测试会重置指定数据库的 `public` schema。不要指向生产或共享开发库。

## 文档

- [Code Wiki（完整代码导读）](docs/code-wiki/README.md)
- [架构方案](docs/architecture.md)
- [领域模型](docs/domain-model.md)
- [API 约定](docs/api.md)
- [行业扩展指南](docs/extension-guide.md)
- [运行与验收手册](docs/operations.md)
- [验收报告](docs/acceptance-report.md)（前 12 节为首版历史证据，当前状态见第 13 节）
- [双引擎重构任务与证据](.trae/specs/jxc-dual-engine-refactor/tasks.md)
