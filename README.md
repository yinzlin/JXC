# JXC 进销存脚手架

基于 Rust、Axum、PostgreSQL/SQLite、可选 Redis 和 Dioxus 的模块化单体进销存基础框架。首版覆盖租户、认证、RBAC、基础资料、采购、销售、库存闭环、事务 Outbox 和行业扩展点。

## 发布形态与六边形边界

| 形态 | `JXC_PROFILE` | Cargo features | 数据库 | Web | 限流 |
| --- | --- | --- | --- | --- | --- |
| 服务端 | `server` | `postgres,redis`（默认） | PostgreSQL | 独立 Dioxus 服务，也可内嵌 | Redis，连接失败回退本地 |
| Windows 单机 | `windows-single` | `sqlite,embedded-web` | SQLite | 内嵌，SPA fallback | 仅进程内 |

端口位于应用层，数据库仓储/写适配器、迁移、管理员初始化、Outbox 和限流存储位于基础设施层。`crates/server/src/composition.rs` 是唯一组合根，根据启动配置和编译 features 组装依赖；领域层、应用层和 HTTP handler 不直接选择数据库。适配器在进程启动时确定，不支持运行时加载 DLL 热插拔。

### 启动配置

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `JXC_PROFILE` | `server` | `server` 或 `windows-single` |
| `DATABASE_URL` | 服务端必填 | PostgreSQL 连接串 |
| `DATABASE_MAX_CONNECTIONS` | 服务端 20 / 单机 4 | 数据库连接池上限 |
| `SQLITE_PATH` | `%LOCALAPPDATA%\JXC\jxc.db` | 单机数据库路径；父目录自动创建 |
| `WEB_MODE` | 服务端 `external` / 单机 `embedded` | `external` 或 `embedded` |
| `RATE_LIMIT_MODE` | 有 Redis URL 时 `redis`，否则 `local` | 单机强制 `local` |
| `RUN_MIGRATIONS` | true | 生产服务端应由独立迁移任务执行 |
| `MIGRATE_ONLY` | false | 迁移后退出 |

完整变量见 `.env.example` 和 [运行与验收手册](docs/operations.md)。管理员密码只用于空库初始化，生产与单机发布必须设置强密码。

- 服务端形态使用 PostgreSQL 作为业务事实来源；Redis 只用于可选跨实例限流。
- Windows 单机形态使用 SQLite 作为唯一业务事实来源，Dioxus Web 静态资源编译进 `jxc.exe`，不需要外部数据库和前端服务。
- SQLite 开启外键、WAL、`busy_timeout`，写用例使用 `BEGIN IMMEDIATE`；Decimal、UUID、时间与 JSON 的映射由基础设施适配器负责。
- 所有业务查询由服务端注入 `tenant_id`，前端不能指定租户。
- 数量与金额使用 `NUMERIC(18,4)` / `rust_decimal::Decimal`。
- 库存写入通过应用层用例，在短事务内锁定余额、校验非负、写台账、改单据、写 Outbox。
- 首版不包含微服务、财务总账、批次/序列号、BOM、动态插件和离线优先。

## 本地开发

### 环境

- Rust stable 1.94+（workspace 最低 1.94；SQLx 0.9.1 与 Dioxus CLI 0.7.10 均在此工具链验证）
- PostgreSQL 16+
- Redis 7+（可选；不可用时自动回退进程内限流）
- Dioxus CLI 0.7.10

### 启动

```powershell
Copy-Item .env.example .env
# 修改 .env 中的 DATABASE_URL 和 BOOTSTRAP_ADMIN_PASSWORD
$env:JXC_PROFILE='server'
$env:DATABASE_URL='postgres://jxc:change-me@127.0.0.1:5432/jxc'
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

## Windows 单机版（单文件）

安装 Rust stable 1.94+、Dioxus CLI 0.7.10，并确保 `wasm-bindgen`、`esbuild` 和 `wasm-opt` 可由 Dioxus CLI 调用。然后执行：

```powershell
.\scripts\build-windows-single.ps1
```

产物为 `target\release\jxc-server.exe`。构建脚本先单独 release 构建 Dioxus，再由 `build.rs` 将 HTML/JS/WASM 嵌入后端二进制；发布时只需分发该 exe，SQLite 文件与日志不是内嵌资源。可通过 `JXC_WEB_DIST` 指定其他 Web 产物目录。

```powershell
$env:JXC_PROFILE='windows-single'
$env:WEB_MODE='embedded'
$env:RATE_LIMIT_MODE='local'
$env:SQLITE_PATH="$env:LOCALAPPDATA\JXC\jxc.db"
$env:BOOTSTRAP_ADMIN_PASSWORD='replace-with-a-strong-password'
.\target\release\jxc-server.exe
```

访问 `http://127.0.0.1:3000`。单机版不支持多进程共享 SQLite，备份前应停止进程或使用 SQLite 在线备份机制。

构建后可运行不依赖 PostgreSQL/Redis 的冒烟验证：

```powershell
.\scripts\smoke-windows-single.ps1 -Binary .\target\release\jxc-server.exe
```

## Docker Compose

```powershell
docker compose -f docker/compose.dev.yaml up --build
```

开发入口为 `http://localhost:8080`，API 为 `http://localhost:3000`。生产模板见 [docker/compose.prod.yaml](docker/compose.prod.yaml)，必须提供 `POSTGRES_PASSWORD` 和 `BOOTSTRAP_ADMIN_PASSWORD`。

生产服务运行在 Linux x86_64 容器中；Windows 10/11 可用于原生开发或通过 Docker Desktop/WSL2 运行容器。Windows 7 不受支持。普通 `docker compose` 不采用 `deploy.replicas`，启动生产验收栈时需显式指定 `--scale api=2 --scale web=1`；Web 双副本应通过 Swarm/Kubernetes 或前置负载均衡提供，不能把两个绑定同一主机端口的容器直接扩为两份。完整运维边界见 [运行与验收手册](docs/operations.md)。

## 验证

```powershell
# 先构建 Web，all-features 检查需要内嵌资源
Set-Location crates/web
dx build --platform web --release --package jxc-web
Set-Location ..\..
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo check -p jxc-server
cargo check -p jxc-server --no-default-features --features sqlite
cargo check -p jxc-server --no-default-features --features sqlite,embedded-web
```

数据库集成测试默认忽略，必须指向数据库名包含 `_test` 的专用库：

```powershell
$env:JXC_INFRA_TEST_DATABASE_URL='postgres://postgres:postgres@127.0.0.1:5432/jxc_infra_test'
$env:JXC_TEST_DATABASE_URL='postgres://postgres:postgres@127.0.0.1:5432/jxc_test'
cargo test -p jxc-infrastructure --test postgres -- --ignored
cargo test -p jxc-server --test api_e2e -- --ignored
```

测试会重置指定数据库的 `public` schema。不要指向生产或共享开发库。

## 文档

- [架构方案](docs/architecture.md)
- [领域模型](docs/domain-model.md)
- [API 约定](docs/api.md)
- [行业扩展指南](docs/extension-guide.md)
- [运行与验收手册](docs/operations.md)
- [验收报告](docs/acceptance-report.md)
