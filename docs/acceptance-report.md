# 首版验收报告

## 1. 范围

本报告对照《进销存脚手架首版实施计划》记录交付物、验证方式和当前证据。计划文件本身不修改。范围包括模块化单体、DDD、租户隔离、基础资料、采购/销售、库存闭环、Outbox、三高措施、Dioxus、容器、CI、测试与文档。

## 2. 交付清单

| 要求 | 交付位置 | 验证方式 |
| --- | --- | --- |
| Workspace 与六边形架构 | 根 `Cargo.toml`、各 crate | 编译与依赖检查 |
| 租户、认证、RBAC、审计 | `server/src/auth.rs`、领域/仓储 | API 与数据库测试 |
| 基础资料 CRUD | `master_data.rs`、迁移、Dioxus 页面 | API 测试与浏览器流程 |
| 采购/销售状态机 | `domain/src/entities`、`application/src/orders.rs` | 领域测试、并发状态测试 |
| 库存事务、台账、幂等 | `infrastructure/src/write.rs`、迁移 | 并发出库与台账一致性测试 |
| Outbox 与扩展点 | `application/src/events.rs`、`extensions/sample-industry` | 应用测试与扩展示例 |
| 限流、超时、并发上限 | `server/src/rate_limit.rs`、Redis store | 单元测试、故障演练 |
| 健康检查、优雅停机 | `server/src/main.rs`、`auth.rs` | 运行检查 |
| Docker、Compose、CI | `docker/`、`.github/workflows/ci.yml` | 镜像构建、Compose 启动 |
| Dioxus 前端 | `crates/web` | 生产构建、浏览器交互 |
| 文档 | `README.md`、`docs/` | 人工核查 |

## 3. 自动化测试矩阵

| 测试 | 覆盖点 | 当前状态 |
| --- | --- | --- |
| `crates/domain/tests/invariants.rs` | 状态机、部分/全部出入库、数量金额边界、失败原子性 | 工作区测试 |
| `crates/application/tests/outbox.rs` | 分页边界、RBAC、单号、正常/失败/无效事件 | 工作区测试 |
| `crates/application/tests/extension_points.rs` | metadata 约束、默认价格与计价策略 | 工作区测试 |
| `server/src/rate_limit.rs` 单元测试 | 分类与客户端限流 | 工作区测试 |
| `crates/infrastructure/tests/postgres.rs` | 迁移重复执行、租户隔离、唯一约束、元数据约束、台账不可变 | 需专用 PostgreSQL |
| `crates/server/tests/api_e2e.rs` | 认证、权限、幂等、分页、入库/出库、库存并发、状态并发、真实跨租户、软删除、元数据回读 | 需专用 PostgreSQL |

数据库测试默认 `#[ignore]`，防止误连生产库。测试 URL 的数据库名必须包含 `_test`，且测试会重置 `public` schema。

## 4. 构建与工程化门槛

最终验收必须记录以下命令的退出码：

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
dx build --platform web --release
docker build -f docker/Dockerfile.server -t jxc-server:verify .
docker build -f docker/Dockerfile.web -t jxc-web:verify .
```

CI 在 Ubuntu 环境执行格式、Clippy、工作区测试、真实 PostgreSQL 集成测试、Dioxus 构建、依赖审计和两个镜像构建。

## 5. 运行验收门槛

- 开发与生产 Compose 均能启动；生产至少两个 API 副本。
- `/health/live` 返回 200；停止数据库时 `/health/ready` 返回 503。
- 停止 Redis 后核心读写仍成功，库存与幂等不变。
- 浏览器完成登录、基础资料创建、采购入库、销售出库、库存查询和退出。
- 同库存并发出库后余额不为负，台账与余额一致。
- 实际完成一次备份恢复演练。
- 在 `docs/operations.md` 的约定环境运行 k6，读 P95 ≤ 300ms、写 P95 ≤ 500ms、错误率 < 0.1%。
- 保存 `EXPLAIN (ANALYZE, BUFFERS)` 结果并记录数据量、硬件和并发假设。

## 6. 已知边界

- 首版不做微服务、财务总账、批次/序列号、BOM、动态插件、离线优先和分库分表。
- 审计为业务响应后 best-effort，不参与业务事务。
- Outbox 至少一次；有外部副作用的行业处理器必须自行按事件 ID 幂等。
- 元数据大小和类型受控，但不是高频筛选字段的替代。
- 状态类请求使用不同幂等键并发时，只有一个状态转换成功；失败方需刷新后重试。
- Docker/PostgreSQL/k6 未安装或未连通时，不得把“脚本已创建”记录为“运行验收通过”。

## 7. 证据记录

本节由最终验收执行结果填写。每条证据应包含命令、退出码、环境、关键输出和产物路径；浏览器证据应包含截图。任何缺失项保持“未验证”，不得以编译通过替代集成、容器、性能或交互验收。

### 7.1 当前恢复轮已确认证据

| 项目 | 命令/环境 | 结果 | 证据 |
| --- | --- | --- | --- |
| 格式检查 | Windows 工作区，`cargo fmt --all -- --check` | 退出码 0 | 本轮终端输出 |
| 严格 Clippy | `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` | 退出码 0 | `target/acceptance/clippy-final-5.log` |
| 工作区测试 | `cargo test --workspace --locked` | 退出码 0；17 个默认测试通过，2 个 PostgreSQL 测试按设计忽略 | `target/acceptance/cargo-test-final-5.log` |
| 服务器 release 构建 | `cargo build --release --locked -p jxc-server --bin jxc-server` | 退出码 0；SQLx 0.9.1 优化构建成功 | `target/acceptance/server-release-final.log`、`server-release-final.exit` |
| PostgreSQL 基础设施集成 | 设置 `JXC_INFRA_TEST_DATABASE_URL=.../jxc_test` 后执行 `cargo test --workspace --locked -- --ignored --nocapture` | 退出码 0；迁移重复执行、租户隔离、唯一/元数据约束、台账不可变通过（1.38s） | `target/acceptance/postgres-tests-final.log`、`postgres-tests-final.exit` |
| PostgreSQL API E2E | 同时设置 `JXC_TEST_DATABASE_URL=.../jxc_api_test` 后执行上述 workspace ignored 命令 | 退出码 0；认证、权限、幂等、分页、入库/出库、库存并发、状态并发、跨租户、软删除和元数据回读通过（16.33s） | `target/acceptance/postgres-tests-final.log`、`postgres-tests-final.exit` |
| 最终服务器镜像 | `docker build -f docker/Dockerfile.server -t jxc-server:verify .`，Rust 1.94 构建阶段 | 退出码 0；镜像 `sha256:8ee97fea4364258605137a6100d611442a6a77ec715a5396e2f66998de2e6923`，运行用户 `10001` | 本轮 Docker build 输出、buildx history `v5065nnt81q2wolkv58p584bz` 与 image inspect |
| 最终 Web 镜像 | `docker build -f docker/Dockerfile.web -t jxc-web:verify .`，Dioxus CLI 0.7.10、wasm-bindgen 0.2.130、esbuild 0.27.3、Binaryen 129 | 退出码 0；最终镜像 `sha256:0013e93971af5ac43eb31a71f361ac2070e0a11c8ae528709ce46724c85541f5`；修复 Nginx 动态 DNS 后重建通过 | `target/acceptance/web-final-build.log`、`web-final-build.exit` |
| Compose 配置与运行 | 开发 Compose；生产 Compose 显式 `--scale api=2 --scale web=1`，使用隔离项目 `jxc-dev-accept`、`jxc-prod-accept` | 退出码 0；双 API 健康、Web 代理健康、数据库停机 ready=503、Redis 停机 API 健康、SIGTERM 退出码 0 | `target/acceptance/compose-verify.txt`、`compose-verify.exit` |
| WASM 目标检查 | `cargo check -p jxc-web --target wasm32-unknown-unknown --locked` | 退出码 0 | `target/acceptance/wasm-check-final-4.log` |
| Web 工具链 | Dioxus CLI 0.7.10、wasm-bindgen 0.2.130、esbuild 0.27.3、Binaryen 129，`NO_DOWNLOADS=1` | 版本命令均退出码 0 | 本轮终端输出 |
| Dioxus 生产构建 | `dx build --platform web --release` | 退出码 0；依赖升级后重新构建，wasm-bindgen 成功 | `target/acceptance/web-build-final-2.log`、`web-build-final-2.exit` |
| 依赖安全审计 | `cargo audit`，SQLx 0.9.1、`time 0.3.47`、`libsqlite3-sys 0.39.0` | 退出码 0；0 个漏洞；1 个 `chrono` 停止维护警告（RustSec 无修复版本） | `target/acceptance/cargo-audit-final-2.log`、`cargo-audit-final-2.exit` |
| Web 静态产物 | workspace 根 `target/dx/jxc-web/release/web/public` | `index.html`、JS 与约 1.66 MB WASM 已生成 | 产物文件清单与 SHA-256 |
| 浏览器 WASM 启动 | Microsoft Edge，`http://127.0.0.1:8081`，最终构建强制刷新 | 登录页渲染正常；JS/WASM 均 200；无未捕获 page error；API 请求因后端未启动返回预期 404 | `target/acceptance/08-static-login-final.png` |
| 最终格式/静态检查/测试 | Windows 工作区重新执行 `cargo fmt --all -- --check`、严格 Clippy、`cargo test --workspace --locked` | 三项退出码均为 0；17 个默认测试通过，2 个 PostgreSQL 测试按设计忽略 | `target/acceptance/delivery-fmt.log`、`delivery-clippy.log`、`delivery-test.log` |
| 浏览器完整业务闭环 | Playwright + Microsoft Edge，生产 Compose `http://127.0.0.1:8080` | 退出码 0；登录、基础资料、采购入库、销售出库、余额=6、台账、15 秒超时恢复、退出共 12 步通过；无 page error | `target/acceptance/ui-flow-report.json`、`resume-ui-flow.log` |
| 浏览器子代理交互验收 | Browser 子代理实际打开生产 Web 并操作 | 登录、六个业务页面、商品新增/搜索、库存台账、空状态、退出通过；创建 SKU `BROWSER-AGENT-1795852263786`；仅未登录 `/api/auth/me` 返回预期 401 | `target/acceptance/browser-agent-*.png` |
| Redis 故障演练 | `docker compose stop redis` 后执行真实 API 闭环，再恢复 Redis | 退出码 0；所有写请求 200；采购/销售同键重放仍为 `completed`；余额 `6.0000`；台账恰好两条且类型正确；Redis 恢复健康 | `target/acceptance/compose-redis-fault-report.json`、`resume-redis-fault.log` |
| 性能种子与 EXPLAIN | 专用生产验收库，PostgreSQL 16，关闭并行 worker 与 JIT | 退出码 0；100 租户、10,003 商品、101,243 库存流水；三条 `EXPLAIN (ANALYZE, BUFFERS)` 均命中预期索引，执行时间 0.448/0.216/0.225 ms | `target/acceptance/runtime-seed-explain.txt`、`resume-seed-explain.log` |
| 最终 k6 基线 | 种子完成后运行 2 分钟；读 5 req/s、写 2 req/s，读/写最大 VU 20/5 | 退出码 0；842 次迭代、846 请求；读 P95 256.56 ms、写 P95 269.04 ms、HTTP 失败率 0%，全部阈值通过 | `target/acceptance/k6-baseline.log`、`k6-baseline-summary.json`、`k6-baseline.exit` |
| 最终备份恢复 | 停止双 API 后 `pg_dump -Fc` 恢复到独立临时库，再恢复 API | 退出码 0；17 张表行数与内容 SHA-256 全部一致；采购/销售各 10,002 张及明细可读；耗时 39 s；双 API 恢复健康 | `target/acceptance/backup-restore.txt`、`resume-backup-restore.log` |
| 最终运行环境 | WSL2 Linux x86_64、4 vCPU、12 GiB RAM、ext4 虚拟磁盘 | Docker 29.4.0、Compose v5.1.2；双 API、Web、PostgreSQL、Redis 最终均健康 | `target/acceptance/runtime-environment.txt` |
| 工作区完整性 | `git diff --check` | 退出码 0；无空白错误 | 本轮终端输出 |

### 7.2 Spec 逐项审计矩阵

本矩阵覆盖实施计划中的架构、业务、API/前端、三高、扩展、工程化和测试验收要求。每项均以当前工作区源码、命令输出或运行产物为证据；脚本存在本身不作为通过依据。

| Spec 要求 | 权威证据 | 状态 |
| --- | --- | --- |
| 模块化单体、六边形架构、领域层无 Web/DB 依赖 | workspace 成员与依赖方向、`crates/domain/Cargo.toml`、严格 Clippy、架构文档 | 通过 |
| 租户上下文、越权防护、租户内唯一约束 | PostgreSQL 基础设施测试、真实 API 跨租户测试、业务表 `tenant_id` 与唯一索引 | 通过 |
| PostgreSQL 唯一事实来源，业务/台账/幂等/Outbox 同事务 | `write.rs` 事务边界、API E2E、Redis 故障重放与台账核对 | 通过 |
| Redis 可选加速层，故障时核心业务降级 | Redis 故障真实演练：登录、基础资料、采购、销售、查询均成功 | 通过 |
| Dioxus Web + Axum REST，共享 DTO，同源 `/api` | contracts workspace、Web API 客户端、Nginx 代理、生产镜像与浏览器实跑 | 通过 |
| workspace 目录、模块依赖、扩展目录、迁移/测试/容器/文档结构 | 当前目录、`Cargo.toml`、CI 与交付文件 | 通过 |
| 身份、租户、登录、RBAC 四角色、审计 | `auth.rs`、`contracts/auth.rs`、RBAC 单测、API E2E、浏览器权限导航 | 通过 |
| 商品、仓库、往来单位 CRUD、分页、软删除、启停用 | API E2E、Dioxus 页面、Browser 子代理实际新增/搜索商品 | 通过 |
| 租户内唯一采购/销售单号 | 编号生成器测试、数据库 `UNIQUE (tenant_id, order_no)`、API E2E | 通过 |
| 采购/销售创建、提交、取消、部分/全部出入库 | 领域状态机测试、API E2E、Playwright 完整闭环 | 通过 |
| 库存余额汇总、不可变台账、受控正负调整 | 迁移约束与 append-only 触发器、集成测试、库存页面 | 通过 |
| 库存变化只走应用层，行锁、稳定锁顺序、短事务、非负约束 | `write.rs`、并发 API E2E、数据库非负约束 | 通过 |
| 定点数量/金额、集中状态流转 | `rust_decimal`、`NUMERIC(18,4)`、领域不变量测试 | 通过 |
| 统一响应、错误码、追踪 ID、分页 | 路由/中间件、API E2E、限流与分页单测 | 通过 |
| 所有写操作 `Idempotency-Key`，租户内唯一 | 中间件/写入端口、唯一约束、API E2E、Redis 故障同键重放 | 通过 |
| Dioxus 登录、应用壳、业务页面、加载/空/错误/校验、权限按钮 | 12 步 Playwright 闭环、Browser 子代理交互与四张截图、15 秒超时恢复 | 通过 |
| Axum/Tokio 异步、无状态 API、水平扩展 | Tokio/Axum 实现、数据库 Session、双 API 副本实跑 | 通过 |
| 数据库/Redis 连接池上限与获取超时 | `main.rs` 5 秒获取超时与连接上限、Redis permit/命令 250 ms 超时 | 通过 |
| 分类限流、超时、并发上限、Redis 快速失败降级 | 单元测试、真实 Redis 停机演练、WASM 15 秒超时实测 14.696 秒 | 通过 |
| `/health/live`、`/health/ready`、优雅停机、双 API | Compose 验收：live/ready=200、数据库停止 ready=503、SIGTERM=0、双副本健康 | 通过 |
| PostgreSQL 持久化、每日备份、独立恢复库演练 | 持久化卷与备份服务、17 表逐表哈希恢复演练、双 API 恢复健康 | 通过 |
| Outbox 至少一次、稳定事件 ID、投递记录、消费端幂等边界 | 应用测试、`outbox_processed_events` 主键、稳定事件 ID 传递、扩展示例与运维边界说明 | 通过 |
| 外部调用超时与有限重试 | Redis 500/250 ms 超时、HTTP 分类超时、Outbox attempts<10 与失败记录 | 通过 |
| 高频字段复合索引、稳定排序分页、汇总表查询 | 迁移索引、仓储查询、EXPLAIN 命中三个预期索引 | 通过 |
| SQLx 受控查询，禁止字符串拼接 SQL | 仓储使用静态 SQL 与 `bind`，数据库集成测试 | 通过 |
| k6 两分钟 P95 与错误率门槛 | 最终基线：读 P95 256.56 ms、写 P95 269.04 ms、失败率 0% | 通过 |
| 编译期行业扩展 crate、事件/策略端口、受控 JSONB | `extensions/sample-industry`、应用策略 Trait、JSONB 约束测试、扩展文档 | 通过 |
| rustfmt、Clippy、cargo test、依赖审计 | 最终三项退出码 0；`cargo audit` 0 漏洞（1 个无修复版本警告） | 通过 |
| tracing 结构化日志串联 request/tenant/user | `auth.rs` span 字段、请求追踪中间件、API E2E | 通过 |
| Argon2、HttpOnly/SameSite/Secure Cookie、审计脱敏 | 认证实现、生产 Cookie 配置、审计测试与源码核查 | 通过 |
| SQLx migrations，生产不自动执行未审核迁移 | 迁移目录、生产 `RUN_MIGRATIONS=false`、独立 migrate 服务 | 通过 |
| `.env.example`、开发/生产 Compose、Dockerfile、CI | 配置与工作流核查、最终两镜像构建、开发/生产 Compose 实跑 | 通过 |
| CI 执行格式、Clippy、单测、Postgres 集成、前端和镜像构建 | `.github/workflows/ci.yml` 六个步骤/作业完整配置；本地等价命令全部通过 | 通过 |
| 领域/应用/数据库/API/并发/故障/性能测试 | 单元与真实 PostgreSQL 日志、并发出库 E2E、Redis 故障报告、k6 报告 | 通过 |
| Dioxus 与两个 Docker 镜像构建验收 | Dioxus release 构建退出码 0；最终镜像 ID 已记录 | 通过 |
| 架构、领域、API、扩展、运维文档与验收报告 | `docs/` 文档与本报告，证据路径可追溯 | 通过 |
| 首版明确不做项 | 实现与文档均保持边界，未引入微服务、财务总账、批次/BOM、动态插件或分库分表 | 通过 |

### 7.3 最终运行证据摘要

#### 环境与数据量

- WSL2 Linux x86_64，Intel Core i7-4600U，4 vCPU，12 GiB RAM，ext4 虚拟磁盘；不声称已确认宿主物理磁盘类型。
- PostgreSQL 16、Redis 7、API 2 副本、Web 1 副本；Docker Engine 29.4.0，Compose v5.1.2。
- k6 启动前：100 个租户、10,003 个商品、10,002 张采购单、10,002 张销售单、101,243 条库存流水。
- 最终备份快照：100 个租户、10,004 个商品、101,485 条库存流水；Browser 子代理在备份演练后额外创建了 1 个验收商品。

#### 故障、性能与恢复

- Redis 停机期间登录、基础资料、采购入库、销售出库、库存查询全部返回 200；同键重放未产生重复单据或流水，余额保持 `6.0000`，台账仅 `purchase_receipt` 与 `sales_shipment` 两条。
- k6 持续 2 分钟，读 5 req/s、写 2 req/s，读/写最大 VU 20/5；实际完成 842 次迭代、846 次 HTTP 请求。读 P95 **256.56 ms**、写 P95 **269.04 ms**、HTTP 失败率 **0%**，全部满足门槛。
- `EXPLAIN (ANALYZE, BUFFERS)`：采购单分页使用 `idx_purchase_orders_tenant_created`，库存余额使用 `idx_stock_balances_product`，库存台账使用 `idx_stock_movements_product_created`；执行时间分别约 0.448 ms、0.216 ms、0.225 ms。
- 备份恢复对 17 张表逐表比较行数与按内容排序后的 SHA-256，全部一致；恢复采购/销售各 10,002 张及明细，耗时 39 秒，随后双 API 均恢复健康。

#### 浏览器证据

- Playwright：12 步完整业务闭环通过，所有写请求 200，控制台错误与 page error 均为空，15 秒超时实测 14,696 ms。
- Browser 子代理：真实登录并访问商品、仓库、往来单位、采购单、销售单、库存；新增并搜索商品成功；库存台账 125 页/2,485 条显示正常；退出成功。唯一 401 为未登录状态访问 `/api/auth/me` 的预期鉴权结果。
- 截图：`target/acceptance/browser-agent-login.png`、`browser-agent-dashboard.png`、`browser-agent-product.png`、`browser-agent-inventory.png`。

### 7.4 最终结论

首版实施计划中的实现、工程化门槛和运行验收均已取得当前工作区下的直接证据，最终状态为 **验收通过**。

最终镜像保持为：

- `jxc-server:verify`：`sha256:8ee97fea4364258605137a6100d611442a6a77ec715a5396e2f66998de2e6923`
- `jxc-web:verify`：`sha256:0013e93971af5ac43eb31a71f361ac2070e0a11c8ae528709ce46724c85541f5`

生产 Compose 为单机多容器基线，不等于 PostgreSQL 主备或跨可用区高可用；该边界已在 `docs/operations.md` 明确。Outbox 为至少一次投递，具有外部副作用的行业处理器必须按稳定事件 ID 自行幂等。上述边界不构成未完成项，但上线前仍应按实际业务 SLA 补充监控、告警、异地备份和数据库高可用方案。

## 8. 六边形双形态演进验收

本节记录 PostgreSQL 服务端与 SQLite Windows 单机双形态演进的增量证据，不覆盖或改写第 7 节的历史首版验收记录。

### 8.1 实现结论

- 应用层新增 `DatabaseHealth`、`Migrator`、`AdminBootstrap`、`RateLimitStore` 端口；服务端通过 `composition.rs` 统一组装 PostgreSQL/SQLite、Redis/本地限流和内嵌/外部 Web。
- PostgreSQL 保留为服务端事实来源；SQLite 使用独立迁移、仓储、写适配器、管理员初始化、健康检查和 Outbox 实现。
- Windows 单机版通过 `sqlite,embedded-web` features 构建；Dioxus release 资源由 `build.rs` 嵌入，运行时由 Axum 提供静态资源与 SPA fallback。
- 增加 `scripts/build-windows-single.ps1` 与 `scripts/smoke-windows-single.ps1`；CI 增加 Windows 单二进制构建、冒烟测试和 artifact 上传。

### 8.2 本轮直接证据

| 项目 | 命令/环境 | 结果 |
| --- | --- | --- |
| 格式 | Windows，`cargo fmt --all -- --check` | 退出码 0 |
| 严格 Clippy | `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 退出码 0 |
| 工作区测试 | `cargo test --workspace` | 退出码 0；18 个默认测试通过，2 个 PostgreSQL 测试按设计忽略 |
| SQLite 集成 | `cargo test -p jxc-infrastructure --no-default-features --features sqlite --test sqlite` | 退出码 0；迁移、幂等初始化、登录/Session、租户隔离、约束、库存、Outbox、append-only 台账通过 |
| 服务端编译 | `cargo check -p jxc-server` | 退出码 0；默认 PostgreSQL + Redis features |
| SQLite 编译 | `cargo check -p jxc-server --no-default-features --features sqlite` | 退出码 0，无警告 |
| 内嵌 Web 编译 | `cargo check -p jxc-server --no-default-features --features sqlite,embedded-web` | 退出码 0 |
| Dioxus 生产构建 | `dx build --platform web --release --package jxc-web` | 退出码 0；HTML、JS、WASM 生成 |
| Windows 单二进制 | `scripts/build-windows-single.ps1` | 退出码 0；生成 `target/release/jxc-server.exe`，大小 10,740,224 字节 |
| 单二进制冒烟 | `scripts/smoke-windows-single.ps1 -Binary target/release/jxc-server.exe` | 退出码 0；SQLite ready、内嵌首页、SPA fallback、登录、权限、商品创建通过 |
| 工作区完整性 | `git diff --check` | 退出码 0；仅有 Git 的 LF/CRLF 提示 |

最终单二进制 SHA-256：`543b6d5818aea1aed1f284534b3ddc665a1c2d85fcef1e84af9cccb0d2759d0c`。该哈希对应本轮最后一次构建，后续任何源码或 Web 资源变更都必须重新构建并更新证据。

### 8.3 本轮未执行项与边界

- 本轮 Windows 环境没有可用的 Docker daemon、`psql` 或 `pg_isready`，因此未重新执行 PostgreSQL 真实数据库集成测试、Compose、镜像和 k6；这些项目沿用第 7 节历史证据，CI 已继续保留真实 PostgreSQL 集成测试。
- 未执行浏览器人工交互验收；本轮验证了内嵌 HTML/SPA 路由和真实 API 冒烟，不等同于完整 WASM 浏览器业务闭环。
- SQLite 单机版仅支持单进程使用，不具备 PostgreSQL 多副本、主备或跨可用区高可用能力。
- 本轮未提交 Git；所有变更保留在工作区，提交由用户决定。
