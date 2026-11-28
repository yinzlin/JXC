# 运行与验收手册

## 1. 环境变量

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `JXC_PROFILE` | `server` | `server` 或 `windows-single` |
| `DATABASE_URL` | 服务端必填 | PostgreSQL 连接串；单机版不使用 |
| `DATABASE_MAX_CONNECTIONS` | 20 / 4 | 服务端 / 单机默认连接池上限 |
| `SQLITE_PATH` | `%LOCALAPPDATA%\JXC\jxc.db` | 单机 SQLite 文件路径 |
| `WEB_MODE` | external / embedded | 服务端 / 单机默认值；embedded 需编译对应 feature |
| `RATE_LIMIT_MODE` | local / redis | 有 `REDIS_URL` 时默认 redis；单机必须 local |
| `RUN_MIGRATIONS` | true | 仅开发开启；生产 API 必须 false |
| `MIGRATE_ONLY` | false | 执行迁移后退出，供 Compose migrate 服务使用 |
| `HOST` / `PORT` | 服务端 `0.0.0.0:3000` / 单机 `127.0.0.1:3000` | 监听地址 |
| `FRONTEND_ORIGIN` | `http://127.0.0.1:8080` | 唯一允许的 CORS Origin |
| `COOKIE_SECURE` | false | 生产 HTTPS 必须 true |
| `SESSION_TTL_HOURS` | 12 | Session 有效期 |
| `BOOTSTRAP_ADMIN_PASSWORD` | `admin12345` | 仅空库初始化使用，生产必须覆盖 |
| `REDIS_URL` | 未设置 | 可选；为空使用进程内限流 |
| `REDIS_MAX_CONNECTIONS` | 16 | Redis permit 并发上限 |
| `RUST_LOG` | info | tracing 过滤级别 |

多实例部署时，每个 API 的数据库连接池上限乘以副本数不能超过 PostgreSQL 可用连接数。

## 2. 支持环境与部署边界

| 用途 | 支持环境 | 说明 |
| --- | --- | --- |
| 生产运行 | Linux x86_64 容器 | 推荐 Docker Engine + Compose；数据库、API、Web 均使用 Linux 镜像 |
| 单机生产运行 | Windows 10/11 x86_64 原生进程 | SQLite + 内嵌 Web 单二进制，不需要容器 |
| 原生开发 | Windows 10/11、Linux | 安装 Rust 1.94+（workspace 最低 1.94）、PostgreSQL 16+；Redis 7+ 可选 |
| Windows 容器开发 | Windows 10/11 + Docker Desktop/WSL2 | 实际服务仍运行在 Linux 容器中 |
| Windows 7 | 不支持 | Rust Edition 2024、Dioxus CLI、PostgreSQL 16、Redis 7 和 Docker Desktop 均无受支持组合 |

当前生产 Compose 是**单机多容器基线**：PostgreSQL 持久化、Redis、每日备份、独立迁移、API/Web 多副本模板。它不包含 PostgreSQL 主备、跨可用区故障转移或备份异地容灾。普通 `docker compose` 会忽略 `deploy.replicas`；API 必须显式使用 `--scale api=2`，Web 本地验收保持一份以避免主机端口冲突。Web 双副本应使用 Swarm/Kubernetes 或前置负载均衡。数据库高可用需要另行引入托管 PostgreSQL、Patroni 等方案并重新验收。

### 2.1 Windows 单机发布与运维

1. 在受控构建机安装 Rust stable 1.94+、Dioxus CLI 0.7.10、`wasm-bindgen`、`esbuild` 与 `wasm-opt`。执行 `.\scripts\build-windows-single.ps1`。
2. 对生成的 `target\release\jxc-server.exe` 做哈希记录和恶意代码扫描，只分发该 exe。首次运行会在 `SQLITE_PATH` 创建数据库和父目录。
3. 设置 `JXC_PROFILE=windows-single`、`WEB_MODE=embedded`、`RATE_LIMIT_MODE=local` 和强 `BOOTSTRAP_ADMIN_PASSWORD`。启动后访问 `/health/ready` 与 `/`。
4. 单机默认监听 `127.0.0.1:3000`。若需局域网访问，显式设置 `HOST`，用 Windows 防火墙限制来源，并在 Caddy/Nginx 终止 TLS；跨公网访问必须设置 `COOKIE_SECURE=true` 和 HTTPS `FRONTEND_ORIGIN`。
5. SQLite 是唯一事实来源。升级前停止进程并复制 `.db`、`-wal`、`-shm`，或使用 SQLite 在线备份；恢复时先在隔离目录验证。不要把 SQLite 文件放在网络共享目录。
6. 单机版只运行一个 API 进程，不配置 PostgreSQL、Redis 或多副本。`/health/ready` 只检查 SQLite；监控磁盘空间、数据库文件增长、备份时间和进程退出事件。
7. 发布前执行 `.\scripts\smoke-windows-single.ps1 -Binary .\target\release\jxc-server.exe`，验证内嵌首页、SPA fallback、登录、权限和商品创建。

`embedded-web` 的 Cargo 构建依赖已生成的 Dioxus release 产物。clean 后必须先构建 Web；可用 `JXC_WEB_DIST` 指向可信的预构建目录。

## 3. 部署流程

### 3.1 首次部署

1. 在 Linux 主机安装 Docker Engine 与 Compose 插件，创建 `.env` 并设置强随机 `POSTGRES_PASSWORD`、`BOOTSTRAP_ADMIN_PASSWORD`。
2. 审核 `migrations/`，构建并推送带不可变标签的 API/Web 镜像。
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
psql -h 127.0.0.1 -U postgres -d jxc_restore_drill -c "SELECT COUNT(*) FROM stock_balances;"
```

验收标准：恢复命令退出码为 0；租户、用户、单据、余额、台账、幂等记录和 Outbox 数量与备份时一致；随机抽取业务单据的明细和状态可读取；临时库验证后删除。生产切换前必须完成一次真实定时备份恢复并记录耗时。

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
- 20 个读 VU、5 个写 VU，持续 2 分钟；读每 200ms 一次，写每 500ms 一次。每副本数据库池 20；数据量为至少 10 万库存流水、1 万商品、100 租户；实际行数在种子脚本和 EXPLAIN 证据中记录。
- 测试商品独立命名，避免污染业务数据。

```powershell
$env:BASE_URL='http://127.0.0.1:8080'
$env:USERNAME='admin'
$env:PASSWORD='change-me'
k6 run tests/k6/baseline.js --summary-export=target/k6-summary.json
```

门槛：读 P95 < 300ms，写 P95 < 500ms，HTTP 失败率 < 0.1%。未在约定环境运行的结果不能作为性能达标证据。

## 7. EXPLAIN ANALYZE

在专用测试库开启统计：

```sql
EXPLAIN (ANALYZE, BUFFERS)
SELECT id, tenant_id, order_no, supplier_id, warehouse_id, status,
       total_amount, metadata, created_at, updated_at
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
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo check -p jxc-server
cargo check -p jxc-server --no-default-features --features sqlite
cargo check -p jxc-server --no-default-features --features sqlite,embedded-web
.\scripts\build-windows-single.ps1
.\scripts\smoke-windows-single.ps1 -Binary .\target\release\jxc-server.exe
docker build -f docker/Dockerfile.server -t jxc-server:verify .
docker build -f docker/Dockerfile.web -t jxc-web:verify .
docker compose -f docker/compose.prod.yaml config --quiet
```

数据库测试和 k6 的前置条件见 [README](../README.md) 与上文。所有命令必须保留退出码和原始输出；不能以“文件存在”代替运行证据。
