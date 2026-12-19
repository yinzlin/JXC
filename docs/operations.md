# 运行与验收手册

## 1. 环境变量

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `JXC_PROFILE` | 服务端构建 `server`；单机二进制 `windows-single` | 可显式覆盖；单机二进制根据编译 features 自动选择 |
| `DATABASE_URL` | 服务端必填 | PostgreSQL 连接串；单机版不使用 |
| `DATABASE_MAX_CONNECTIONS` | 20 / 4 | 服务端 / 单机默认连接池上限 |
| `SQLITE_PATH` | `jxc-server.exe` 同目录的 `jxc.db` | 单机 SQLite 文件路径；可显式覆盖 |
| `WEB_MODE` | external / embedded | 服务端 / 单机默认值；embedded 需编译对应 feature |
| `RATE_LIMIT_MODE` | local / redis | 有 `REDIS_URL` 时默认 redis；单机必须 local |
| `RUN_MIGRATIONS` | true | 生产服务端 API 必须 false；Windows 单机版默认 true，用于空库初始化和升级 |
| `MIGRATE_ONLY` | false | 执行迁移后退出，供 Compose migrate 服务使用 |
| `HOST` / `PORT` | 服务端 `0.0.0.0:3000` / 单机 `127.0.0.1:3000` | 监听地址 |
| `FRONTEND_ORIGIN` | `http://127.0.0.1:8080` | 唯一允许的 CORS Origin |
| `COOKIE_SECURE` | false | 生产 HTTPS 必须 true |
| `SESSION_TTL_HOURS` | 12 | Session 有效期 |
| `BOOTSTRAP_ADMIN_PASSWORD` | 未设置时为 `admin12345` | 仅空库初始化使用；仓库开发 `.env` 另设本机开发密码，生产必须覆盖 |
| `REDIS_URL` | 未设置 | 可选；为空使用进程内限流 |
| `REDIS_MAX_CONNECTIONS` | 16 | Redis permit 并发上限 |
| `RUST_LOG` | info | tracing 过滤级别 |

仓库根目录 `.env` 是经确认公开的本机开发默认配置，不应包含生产密码或外部服务密钥；`.env.production` 等其他环境文件仍被忽略。生产环境应通过部署平台或系统环境变量注入敏感配置。

多实例部署时，每个 API 的数据库连接池上限乘以副本数不能超过 PostgreSQL 可用连接数。

## 2. 支持环境与部署边界

| 用途 | 支持环境 | 说明 |
| --- | --- | --- |
| 生产运行 | Linux x86_64 容器 | 推荐 Docker Engine + Compose；数据库、API、Web 均使用 Linux 镜像 |
| 单机生产运行 | Windows 10/11 x86_64 原生进程 | SQLite + 内嵌 Web 单二进制，不需要容器 |
| 原生开发 | Windows 10/11、Linux | 安装 Rust 1.94+（workspace 最低 1.94）、PostgreSQL 16+；Redis 7+ 可选 |
| Windows 容器开发 | Windows 10/11 + Docker Desktop/WSL2 | 实际服务仍运行在 Linux 容器中 |
| Windows 7 | 单 exe 已实测通过（2026-12-20） | Win7 SP1 x64 单 exe 核心流程（启动、登录、入库、出库、重启后查询）经用户确认在外部真机实测通过；原始 E1–E12 证据由用户方留存，详见 [Win7 实机验证方案](verification-win7.md)。Docker、PostgreSQL 16、Redis 7 仍无受支持的 Win7 组合，容器形态不面向 Win7 |

当前生产 Compose 是**单机多容器基线**：PostgreSQL 持久化、Redis、每日备份、独立迁移、API/Web 多副本模板。它不包含 PostgreSQL 主备、跨可用区故障转移或备份异地容灾。普通 `docker compose` 会忽略 `deploy.replicas`；API 必须显式使用 `--scale api=2`，Web 本地验收保持一份以避免主机端口冲突。Web 双副本应使用 Swarm/Kubernetes 或前置负载均衡。数据库高可用需要另行引入托管 PostgreSQL、Patroni 等方案并重新验收。

### 2.1 Windows 单机发布与运维

1. 在受控构建机安装 Rust stable 1.94+、Dioxus CLI 0.7.10、`wasm-bindgen`、`esbuild` 与 `wasm-opt`。执行 `.\scripts\build-windows-single.ps1`。
2. 执行 `.\scripts\package-windows-single.ps1 -Version 0.1.2` 生成生产发布包。脚本默认携带经版本和 SHA-256 校验的 `caddy.exe`、`CADDY-LICENSE.txt`、部署脚本和 `manifest.json`；构建机没有 Caddy 时可用 `-CaddyBinary` 指定官方二进制。
3. 对生成的 `target\release\jxc-server.exe` 做哈希记录和恶意代码扫描，分发完整发布包。仅运行后端时可以只分发该 exe；首次运行会在 exe 同目录创建 `jxc.db`，发布目录必须允许运行账号写入。
4. 单机二进制无需设置 `JXC_PROFILE`，会自动使用 `windows-single`；`WEB_MODE=embedded`、`RATE_LIMIT_MODE=local` 也是默认值。首次初始化前必须设置强 `BOOTSTRAP_ADMIN_PASSWORD`，启动后访问 `/health/ready` 与 `/`。
5. 单机默认监听 `127.0.0.1:3000`。生产安装器通过包内 Caddy 提供本机、局域网和域名 HTTPS；如需复用系统 Caddy，可显式传入 `-CaddyBinary`。不要将 3000 端口直接暴露到局域网或公网。
6. SQLite 是唯一事实来源。升级前停止进程并复制 `.db`、`-wal`、`-shm`，或使用 SQLite 在线备份；恢复时先在隔离目录验证。不要把 SQLite 文件放在网络共享目录。
7. 单机版只运行一个 API 进程，不配置 PostgreSQL、Redis 或多副本。`/health/ready` 只检查 SQLite；监控磁盘空间、数据库文件增长、备份时间和进程退出事件。
8. 发布前执行 `.\.\scripts\smoke-windows-single.ps1 -Binary .\target\release\jxc-server.exe`，验证默认数据库创建在 exe 同目录，并覆盖内嵌首页、SPA fallback、登录、权限、商品创建、修改密码、会话失效和在线备份。

`embedded-web` 的 Cargo 构建依赖已生成的 Dioxus release 产物。clean 后必须先构建 Web；可用 `JXC_WEB_DIST` 指向可信的预构建目录。

若双击单机 exe 后窗口一闪而过，先在 PowerShell 中直接运行 `target\release\jxc-server.exe` 查看错误。单机二进制未设置 `JXC_PROFILE` 时应自动使用 `windows-single`；默认数据库为 exe 同目录的 `jxc.db`。如果 exe 同目录存在 `.env` 且其中写了 `JXC_PROFILE=server` 或自定义 `SQLITE_PATH`，会显式覆盖默认值。端口被占用、exe 所在目录无写入权限也会导致启动失败。

旧版默认位置 `%LOCALAPPDATA%\JXC\jxc.db` 不会自动迁移。已有数据时，先停止应用，再使用 SQLite 在线备份；若采用停机复制，必须完整复制 `jxc.db`、`jxc.db-wal` 和 `jxc.db-shm`，并在隔离目录验证后再切换。

### 2.2 双击启动与生产环境边界

双击只是启动方式，不代表应用已自动完成生产加固。推荐使用[Windows 单机生产部署包](../deploy/windows/README.md)，其中包含 `jxc-server.exe`、包内 `caddy.exe` 与许可证、Caddy 配置、安装/升级、自启、备份与恢复演练脚本。生产单机部署至少应完成：

1. 将 exe 放在独立、可写、受限的目录（例如 `C:\JXC`），不要放在网络共享目录。
2. 首次初始化前通过 `.env` 或系统环境变量设置强 `BOOTSTRAP_ADMIN_PASSWORD`；该密码只用于空库初始化。
3. 使用 Windows 任务计划程序或服务管理进程，配置登录自启、失败重启和退出告警，不依赖人工双击。
4. 每日备份 exe 同目录的 SQLite 数据库，保留异地副本并定期演练恢复；监控磁盘空间和数据库文件增长。
5. 默认仅监听 `127.0.0.1`。需要局域网或公网访问时，限制防火墙来源，使用 Caddy/Nginx 终止 TLS，并设置 `COOKIE_SECURE=true` 与 HTTPS `FRONTEND_ORIGIN`。

### 2.3 Windows 本机开发与正式运维批处理

`scripts` 目录提供 8 个 Windows `.cmd` 批处理，用于在源码工作区执行开发、发布和运维。批处理只是现有 PowerShell 脚本与配置的入口，不改变业务架构。

| 批处理 | 参数 | 行为 |
| --- | --- | --- |
| `dev-build.cmd` | 无 | 停止 3100 旧服务，先 release 构建 Dioxus，再以 `sqlite,embedded-web` 构建开发后端 |
| `dev-start.cmd` | 无；可用 `JXC_DEV_DB` 覆盖数据库路径 | 默认使用 `E:\JXC\.dev-data\jxc-dev.db` 启动 `127.0.0.1:3100`；不存在时自动建库并执行 v2 迁移，旧版数据库仍会被代际守卫拒绝 |
| `dev-stop.cmd` | 无 | 只停止 3100 端口上的 `jxc-server.exe` |
| `release-package.cmd` | `[版本号] [输出目录]` | 调用 `package-windows-single.ps1`；默认使用时间戳版本和系统 Caddy |
| `prod-backup.cmd` | `[安装目录]` | 在线备份数据库、复制当前 exe，并生成备份 SHA-256 文本清单 |
| `prod-update.cmd` | `<发布包目录> [安装目录] [局域网IP] [Caddy路径]` | 自动备份后调用 `install-production.ps1`，需要管理员权限 |
| `prod-status.cmd` | `[安装目录] [局域网IP]` | 检查任务状态、本机和局域网 HTTPS 就绪接口、正式文件、备份和日志 |
| `prod-test-restore.cmd` | `<备份数据库路径> [期望SHA256] [安装目录]` | 调用 `test-restore.ps1` 在隔离副本中演练，需要管理员权限 |

所有命令均在源码根目录 `E:\JXC` 执行。当前机器的默认正式参数为安装目录 `C:\JXC`、局域网 IP `192.168.1.134`、Caddy 路径 `C:\Program Files\Caddy\caddy.exe`；参数变化时必须显式覆盖。

开发调试：

```powershell
.\scripts\dev-build.cmd
.\scripts\dev-start.cmd
# 访问 http://127.0.0.1:3100，按 Ctrl+C 停止；也可另开终端执行 dev-stop.cmd
```

前端资源嵌入后端，因此修改页面后必须先运行 `dev-build.cmd`，再重启开发服务。`dev-build.cmd` 会自动停止 3100 端口上的旧开发进程，避免 Windows 占用正在运行的 `jxc-server.exe`。只修改后端时也必须重新构建并重启，正在运行的进程不会热更新。

发布更新：

```powershell
.\scripts\release-package.cmd 0.1.3
# 以管理员身份打开 PowerShell
.\scripts\prod-update.cmd "E:\JXC\target\release\jxc-windows-single-0.1.3"
.\scripts\prod-status.cmd
```

`release-package.cmd` 默认输出到 `target\release\jxc-windows-single-<版本号>`，也可通过第二个参数指定输出目录；输出目录必须不存在。`prod-update.cmd` 不接受 `-AdminPassword` 和 `-ExistingDatabase`，用于已有正式库升级，不会重置现有密码或覆盖正式数据库。

手动备份与恢复演练：

```powershell
.\scripts\prod-backup.cmd
.\scripts\prod-test-restore.cmd "C:\JXC\backups\manual-实际时间戳.db" "<对应sha256.txt中的值>"
```

备份文件包含密码哈希和业务数据，必须限制 ACL 并加密异地保存。恢复演练不会覆盖生产库。正式更新失败时停止任务，保留事故现场，使用更新前保存的旧 exe 和配套数据库备份回滚；不要自动执行破坏性反向迁移。

## 3. 部署流程

### 3.1 首次部署

1. 在 Linux 主机安装 Docker Engine 与 Compose 插件，创建 `.env` 并设置强随机 `POSTGRES_PASSWORD`、`BOOTSTRAP_ADMIN_PASSWORD`。
2. 审核 `migrations-v2/postgres/`，构建并推送带不可变标签的 API/Web 镜像。
3. 执行 `docker compose -f docker/compose.prod.yaml config --quiet`，再运行一次性 migrate 服务（`RUN_MIGRATIONS=true`, `MIGRATE_ONLY=true`）。
4. 以 `RUN_MIGRATIONS=false` 启动两个 API 副本：`docker compose -f docker/compose.prod.yaml up -d --build --scale api=2`。
5. 在反向代理终止 TLS，设置 `FRONTEND_ORIGIN=https://实际域名` 与 `COOKIE_SECURE=true`，只经代理开放 Web。
6. 检查 `/health/live` 与 `/health/ready`，观察错误率、P95、数据库连接和 Outbox attempts。
7. 执行登录、采购入库、销售出库、幂等重放和 Redis 故障冒烟测试，并保存证据。

### 3.2 日常巡检与升级

- 每日：检查两个 API/Web 容器状态、就绪探针、5xx、P95、数据库连接池、磁盘空间、最近备份和 Outbox 失败 attempts。
- 每周：抽检备份可恢复性、审计日志、Redis 降级告警、慢查询与索引膨胀。
- 升级前：备份数据库，确认迁移向后兼容；先迁移，再滚动更新应用。出现问题时优先回滚应用，不自动执行破坏性反向迁移。
- 日志：`docker compose -f docker/compose.prod.yaml logs --since=1h api web`；结构化日志应带 `request_id`、`tenant_id`、`user_id`。生产应接入集中日志、指标与告警，不能只保留容器标准输出。
- 备份：每日 `pg_dump -Fc` 只是第一层；限制容器磁盘占用并将副本加密传输到异地对象存储，设置保留期与恢复演练。
- Redis 是可选依赖，不写入业务事实；停止后 API 应回退进程内限流。恢复后确认跨实例 Redis 键与 TTL 正常。

本地生产形态验收命令如下；该命令仅用于隔离验收环境，不代表已完成数据库高可用或性能验收：

```powershell
$env:POSTGRES_PASSWORD='local-verify-password'
$env:BOOTSTRAP_ADMIN_PASSWORD='local-admin-password'
docker compose -f docker/compose.prod.yaml config --quiet
docker compose -f docker/compose.prod.yaml up -d --build --scale api=2 --scale web=1
docker compose -f docker/compose.prod.yaml ps
```

## 4. 备份与恢复演练

备份服务每天生成 `/backups/jxc-YYYYMMDDHHMMSS.dump`。恢复必须使用独立临时库，不能覆盖生产：

```powershell
createdb -h 127.0.0.1 -U postgres jxc_restore_drill
pg_restore -h 127.0.0.1 -U postgres -d jxc_restore_drill --clean --if-exists .\jxc-backup.dump
# 旧库存读模型（未绑定 goods 的历史商品仍可能使用）
psql -h 127.0.0.1 -U postgres -d jxc_restore_drill -c "SELECT COUNT(*) FROM stock_balances;"
# v2 库存事实、成本流水与幂等/Outbox
psql -h 127.0.0.1 -U postgres -d jxc_restore_drill -c "SELECT COUNT(*) FROM stocks;"
psql -h 127.0.0.1 -U postgres -d jxc_restore_drill -c "SELECT COUNT(*) FROM stock_flows;"
psql -h 127.0.0.1 -U postgres -d jxc_restore_drill -c "SELECT COUNT(*) FROM stock_cost_flows;"
psql -h 127.0.0.1 -U postgres -d jxc_restore_drill -c "SELECT COUNT(*) FROM idempotency_records;"
psql -h 127.0.0.1 -U postgres -d jxc_restore_drill -c "SELECT COUNT(*) FROM outbox_events;"
```

恢复后除比对各表行数外，还应按租户执行 v2 库存对账（API 或 `reconcile_stocks` 入口），确认 `stocks.qty` 与 `stock_flows` 累计方向一致、成本余额与 `stock_cost_flows` 一致；旧 `stock_balances` 需与备份时逐主键比对，不能只看总行数。

验收标准：恢复命令退出码为 0；租户、用户、单据、旧余额、v2 库存余量/流水/成本、幂等记录和 Outbox 数量与备份时一致；随机抽取业务单据的明细和状态可读取；临时库验证后删除。生产切换前必须完成一次真实定时备份恢复并记录耗时。

## 5. Redis 故障测试

1. 在 Compose 环境执行 `docker compose stop redis`。
2. 验证登录、商品创建、采购入库、销售出库、库存查询仍可完成。
3. 验证日志出现 Redis 失败和本地限流回退告警。
4. 验证库存不为负、台账与余额一致、重复幂等请求不产生重复流水。
5. 执行 `docker compose start redis`，确认跨实例限流恢复。

Redis 不应成为 `/health/ready` 的硬依赖；PostgreSQL 不可用时就绪检查返回 503。

## 6. 性能基线

`tests/k6/baseline.js` 的约定环境：

- 单机 WSL2 Linux x86_64，4 vCPU，12 GiB RAM，ext4 虚拟磁盘；WSL 不暴露宿主物理磁盘类型，因此本基线不声称已确认物理 SSD。
- PostgreSQL 16、API 与 Redis 均运行在同一 WSL 主机；API 使用 2 副本，Web 使用 1 副本。
- 20 个读 VU、5 个写 VU，持续 2 分钟；读每 200ms 一次，写每 500ms 一次。每副本数据库池 20；性能目标数据量为至少 10 万库存流水、1 万商品、100 租户，实际行数在独立种子脚本和 EXPLAIN 证据中记录。
- **种子已补齐（2026-12-18）**：`tests/k6/seed-large.sql` 可复现生成 100 租户 / 1 万商品 / 10 万 v2 库存流水；`docs/k6-large-data-report.md` 记录了在 PostgreSQL 19 专用库 `jxc_perf_test` 上的真实执行结果（smoke/read/write/baseline 四个脚本全部退出码 0，读 P95 26.87ms、写 P95 35.41ms、失败率 0%），并附 EXPLAIN 证据。第 6 节门槛在本机 Windows 单副本环境下已实测达标；与约定的 WSL2/API 双副本拓扑不同，数值不作跨环境等同结论。
- **`baseline.js` 的 `setup()` 仍只建 1 商品 1 仓**：它依赖外部种子提供大数据量；脱离 `seed-large.sql` 单独运行时只能做小数据量回归，不能作为大数据量达标证据。
- 测试商品独立命名，避免污染业务数据；压测必须使用专用测试库，不得指向生产。

```powershell
$env:BASE_URL='http://127.0.0.1:8080'
$env:USERNAME='admin'
$env:PASSWORD='change-me'
k6 run tests/k6/baseline.js --summary-export=target/k6-summary.json
```

门槛：读 P95 < 300ms，写 P95 < 500ms，HTTP 失败率 < 0.1%。未在约定环境运行的结果不能作为性能达标证据。

### 6.1 最小可跑测试（功能/通路冒烟，非性能达标证据）

为让"装好 k6 就能立即跑"的验证有明确入口，`tests/k6/` 提供三个独立小脚本，均只建 1 商品 1 仓的最小夹具：

| 脚本 | 覆盖 | 默认负载 | 阈值 |
| --- | --- | --- | --- |
| `tests/k6/smoke.js` | `/health/live`、`/health/ready`、登录、`/api/products`、`/api/v2/stocks` 只读 | 1 VU × 3 次迭代，无种子、无写 | `http_req_failed < 1%` |
| `tests/k6/read.js` | v2 库存余额与商品分页读 | 5 req/s，30 s，5 VU | 读 P95 < 300ms、失败率 < 0.1% |
| `tests/k6/write.js` | 库存调整写（每次唯一 `Idempotency-Key`） | 2 req/s，30 s，5 VU | 写 P95 < 500ms、失败率 < 0.1% |

`tests/k6/common.js` 为三者共享的登录/夹具/幂等写辅助；登录 Cookie 名为 `jxc_session`，写接口均带 `Idempotency-Key`。运行方式：

```powershell
$env:BASE_URL='http://127.0.0.1:8080'
$env:USERNAME='admin'
$env:PASSWORD='change-me'
k6 run tests/k6/smoke.js
k6 run tests/k6/read.js
k6 run tests/k6/write.js
# 可调：READ_RATE / WRITE_RATE / DURATION / READ_VUS / WRITE_VUS
```

**边界**：上述三个脚本单独运行只证明 API 通路与小数据量时延；**大数据量 NFR-2 达标证据**来自 `tests/k6/seed-large.sql` 种子 + `baseline.js`，见 `docs/k6-large-data-report.md`。可承载 k6 的 Compose 验收环境准备见 `docs/verification-docker.md`。

## 7. EXPLAIN ANALYZE

在专用测试库开启统计：

```sql
EXPLAIN (ANALYZE, BUFFERS)
SELECT id, tenant_id, order_no, supplier_id, warehouse_id, status,
       total_amount, created_at, updated_at
FROM purchase_orders
WHERE tenant_id = '00000000-0000-0000-0000-000000000001'
ORDER BY created_at DESC, id DESC
LIMIT 50 OFFSET 0;

EXPLAIN (ANALYZE, BUFFERS)
SELECT tenant_id, warehouse_id, product_id, quantity, updated_at
FROM stock_balances
WHERE tenant_id = '00000000-0000-0000-0000-000000000001'
  AND product_id = '00000000-0000-0000-0000-000000000002'
ORDER BY warehouse_id, product_id
LIMIT 50 OFFSET 0;
```

检查是否使用租户复合索引、是否全表扫描、排序是否落盘、估算行数与实际行数是否偏差过大。禁止对生产大表直接执行高成本 ANALYZE。

## 8. 自动验收命令

启用 `embedded-web` 的所有 features 检查前，必须先完成 Web release 构建：

```powershell
Set-Location crates/web
dx build --platform web --release --package jxc-web
Set-Location ..\..
cargo fmt --all -- --check
cargo test -p jxc-domain --test architecture_boundaries -- --test-threads=1
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo test -p jxc-infrastructure --no-default-features --features sqlite --test catalog --test sqlite
cargo check -p jxc-server
cargo check -p jxc-server --no-default-features --features sqlite
cargo check -p jxc-server --no-default-features --features sqlite,embedded-web
.\scripts\build-windows-single.ps1
.\scripts\smoke-windows-single.ps1 -Binary .\target\release\jxc-server.exe
.\scripts\package-windows-single.ps1 -Version 0.1.2
docker build -f docker/Dockerfile.server -t jxc-server:verify .
docker build -f docker/Dockerfile.web -t jxc-web:verify .
docker compose -f docker/compose.prod.yaml config --quiet
```

数据库测试和 k6 的前置条件见 [README](../README.md) 与上文。PostgreSQL 主数据/库存/单据等 ignored 测试设置 `JXC_INFRA_TEST_DATABASE_URL` 且数据库名以 `_test` 结尾后，必须使用 `--test-threads=1` 串行执行（各用例会重置 `public` schema）：`cargo test -p jxc-infrastructure --no-default-features --features postgres --test postgres -- --ignored --test-threads=1`。2026-12-16 本机 PG19 / `jxc_infra_test` 已验证 postgres 16/16、stock_bill_pg_v2 5/5 及 ledger/reservation/reconciliation/expiry/external-mapping/food/schema/foundation/opening 对应 PG 场景（11 个测试文件合计 31 个 ignored 场景）；设置 `JXC_TEST_DATABASE_URL`（同样必须指向 `_test` 库）后，`cargo test -p jxc-server --no-default-features --features postgres --test api_e2e -- --ignored --test-threads=1` 也已在真实双 server 副本下通过。Docker/Compose 发布形态、Windows 单 exe 全流程和大数据量 k6/EXPLAIN 仍需在具备条件的环境另行验收；k6 种子缺口见第 6 节。SQLite 回归覆盖主数据、桥接、审计、统一单据、预占、对账、分类删除/排序、并发同键创建和完整库存重放矩阵。所有命令必须保留退出码和原始输出；不能以“文件存在”代替运行证据。

## 9. Task 15 运维演练记录（2026-12-18）

### 9.1 SQLite 升级、备份、恢复、巡检

以下命令在仓库根目录的 Git Bash 中实际执行，退出码均为 0。演练用最小内嵌 Web 产物只用于满足 `windows-single` 的构建校验，不代表 Web 发布验收。

```bash
mkdir -p .ops-rehearsal/web-dist
# .ops-rehearsal/web-dist/index.html 为最小占位页
JXC_WEB_DIST=e:/JXC/.ops-rehearsal/web-dist \
  cargo build -p jxc-server --no-default-features --features sqlite,embedded-web

# 升级：空库迁移连续执行两次，第二次仍应成功
JXC_PROFILE=windows-single SQLITE_PATH=.ops-rehearsal/rehearsal.db \
  WEB_MODE=embedded RATE_LIMIT_MODE=local RUN_MIGRATIONS=true MIGRATE_ONLY=true \
  BOOTSTRAP_ADMIN_PASSWORD='OpsRehearsal!2026' ./target/debug/jxc-server.exe

# 在线备份：VACUUM INTO + quick_check + 备份文件二次校验
./target/debug/jxc-server.exe backup \
  --database .ops-rehearsal/rehearsal.db --output .ops-rehearsal/backup.db

# 恢复演练：复制到隔离路径，再用迁移入口打开并再次备份校验
cp .ops-rehearsal/backup.db .ops-rehearsal/restored.db
JXC_PROFILE=windows-single SQLITE_PATH=.ops-rehearsal/restored.db \
  WEB_MODE=embedded RATE_LIMIT_MODE=local RUN_MIGRATIONS=true MIGRATE_ONLY=true \
  BOOTSTRAP_ADMIN_PASSWORD='OpsRehearsal!2026' ./target/debug/jxc-server.exe
./target/debug/jxc-server.exe backup \
  --database .ops-rehearsal/restored.db --output .ops-rehearsal/restored-check.db

# 巡检：在恢复库上启动服务，登录后创建仓库，再触发日检并查询记录
JXC_PROFILE=windows-single SQLITE_PATH=.ops-rehearsal/restored.db \
  WEB_MODE=embedded RATE_LIMIT_MODE=local RUN_MIGRATIONS=true \
  BOOTSTRAP_ADMIN_PASSWORD='OpsRehearsal!2026' HOST=127.0.0.1 PORT=3210 \
  ./target/debug/jxc-server.exe
curl -sS -c .ops-rehearsal/cookies.txt -H 'Content-Type: application/json' \
  -X POST http://127.0.0.1:3210/api/auth/login \
  --data '{"username":"admin","password":"OpsRehearsal!2026"}'
curl -sS -b .ops-rehearsal/cookies.txt -H 'Content-Type: application/json' \
  -H 'Idempotency-Key: ops-warehouse-2' -X POST http://127.0.0.1:3210/api/warehouses \
  --data '{"code":"OPS-W","name":"Ops Warehouse","address":null}'
curl -sS -b .ops-rehearsal/cookies.txt -H 'Idempotency-Key: ops-recon-run-3' \
  -X POST http://127.0.0.1:3210/api/v2/reconciliation/run
curl -sS -b .ops-rehearsal/cookies.txt \
  'http://127.0.0.1:3210/api/v2/reconciliation/runs'
```

实际结果：两次 `MIGRATE_ONLY` 均输出 `database migrations completed`；备份输出 `SQLite 备份完成`；恢复库再次迁移和备份均成功；巡检返回 `balanced=true, issues_total=0`，`runs` 查询返回同一条记录，`total=1`。注意空库没有任何仓库时巡检会因无可巡检范围返回 `FORBIDDEN`，这是预期边界，需先建立至少一个有效仓库。

### 9.2 PostgreSQL 升级、迁移与分区维护

```bash
# 生产 PG 升级：由独立 migrate 服务执行，API 进程保持 RUN_MIGRATIONS=false
DATABASE_URL='postgres://.../jxc_prod' JXC_PROFILE=server \
  RUN_MIGRATIONS=true MIGRATE_ONLY=true ./target/debug/jxc-server.exe

# SQLite→PG 离线迁移（源库只读，目标库需为专用库）
./target/debug/jxc-server.exe migrate-to-pg \
  --database .ops-rehearsal/rehearsal.db \
  --database-url "$JXC_INFRA_TEST_DATABASE_URL" --batch-size 500

# PG19 滚动分区维护
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f scripts/pg19/partition-maintenance.sql

# PG 物理备份与恢复（生产环境执行；本机演练环境缺少客户端，未实际执行）
pg_dump -Fc --no-owner "$DATABASE_URL" -f jxc-prod.dump
pg_restore --clean --if-exists --no-owner -d "$DATABASE_URL" jxc-prod.dump
```

实际执行证据：0060 迁移在 `PG_VERSION=19.0 / server_version_num=190000` 的一次性库上通过 `PgMigrator` 应用；分区测试验证预建重复执行、分区写入读回、过期分区 `DETACH` 与滚动维护 JSON 输出。`migrate-to-pg` 的核心流程由 server 二进制的 ignored 测试连续执行两次，第二次写入 0 行；UUID、行数、`stocks`/`stock_flows`/`stock_cost_flows` 的定点汇总一致。当前演练机没有 `psql`、`pg_dump`、`pg_restore` 或 Docker，因此 `psql` 脚本入口和 PG 物理备份/恢复命令**未实际演练**，不能按 5/5 登记。

### 9.3 TR-15.4 自评

自评 **4/5**：SQLite 备份/恢复/升级/巡检命令、PG v2 升级与 0060 分区维护、SQLite→PG 迁移流程均已实际执行；PG 物理备份/恢复因缺少 PG 客户端未演练，因此不宣称达到 5/5。若要提升到 5/5，需要在具备 `pg_dump`/`pg_restore` 的 PG19 环境按 9.2 命令完整演练，并保留退出码、转储文件哈希和恢复后校验输出。
