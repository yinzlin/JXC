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
| `crates/application/tests/extension_points.rs` | 默认价格与计价策略 | 工作区测试 |
| `server/src/rate_limit.rs` 单元测试 | 分类与客户端限流 | 工作区测试 |
| `crates/infrastructure/tests/postgres.rs` | 迁移重复执行、租户隔离、唯一约束、台账不可变 | 需专用 PostgreSQL |
| `crates/server/tests/api_e2e.rs` | 认证、权限、幂等、分页、入库/出库、库存并发、状态并发、真实跨租户、软删除 | 需专用 PostgreSQL |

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
- 行业扩展统一使用正式扩展表，不向通用主数据表添加行业字段。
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
| PostgreSQL 基础设施集成 | 设置 `JXC_INFRA_TEST_DATABASE_URL=.../jxc_test` 后执行 `cargo test --workspace --locked -- --ignored --nocapture` | 退出码 0；迁移重复执行、租户隔离、唯一约束、台账不可变通过（1.38s） | `target/acceptance/postgres-tests-final.log`、`postgres-tests-final.exit` |
| PostgreSQL API E2E | 同时设置 `JXC_TEST_DATABASE_URL=.../jxc_api_test` 后执行上述 workspace ignored 命令 | 退出码 0；认证、权限、幂等、分页、入库/出库、库存并发、状态并发、跨租户和软删除通过（16.33s） | `target/acceptance/postgres-tests-final.log`、`postgres-tests-final.exit` |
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
| 工作区测试 | `cargo test --workspace` | 退出码 0；20 个默认测试通过，2 个 PostgreSQL 测试按设计忽略 |
| SQLite 集成 | `cargo test -p jxc-infrastructure --no-default-features --features sqlite --test sqlite` | 退出码 0；迁移、幂等初始化、登录/Session、租户隔离、约束、库存、Outbox、append-only 台账通过 |
| 服务端编译 | `cargo check -p jxc-server` | 退出码 0；默认 PostgreSQL + Redis features |
| SQLite 编译 | `cargo check -p jxc-server --no-default-features --features sqlite` | 退出码 0，无警告 |
| 内嵌 Web 编译 | `cargo check -p jxc-server --no-default-features --features sqlite,embedded-web` | 退出码 0 |
| Dioxus 生产构建 | `dx build --platform web --release --package jxc-web` | 退出码 0；HTML、JS、WASM 生成 |
| Windows 单二进制 | `scripts/build-windows-single.ps1` | 退出码 0；生成 `target/release/jxc-server.exe`，大小 10,741,248 字节 |
| 单二进制冒烟 | `scripts/smoke-windows-single.ps1 -Binary target/release/jxc-server.exe` | 退出码 0；未设置 `JXC_PROFILE`/`SQLITE_PATH`，数据库创建在 exe 同目录；SQLite ready、内嵌首页、SPA fallback、登录、权限、商品创建通过 |
| SQLite 旧库迁移 | SQLite 3.49.1 `.backup`，源库 `%LOCALAPPDATA%\JXC\jxc.db`，目标 `target/release/jxc.db` | `PRAGMA integrity_check=ok`；源库与目标库完整 `.dump` 均为 370 行且一致；新 exe 打开目标库后 `/health/ready=200` |
| 工作区完整性 | `git diff --check` | 退出码 0；仅有 Git 的 LF/CRLF 提示 |

最终单二进制 SHA-256：`157e064caf9669565ec44f23c8a6ca2658b6bfe42c54db7b0cb5e5dac254255b`。该哈希对应修复“双击单机 exe 默认选择 server profile”并将默认 SQLite 路径调整为 exe 同目录后的最后一次构建；显式 `JXC_PROFILE` 和 `SQLITE_PATH` 仍可覆盖默认值。

### 8.3 本轮未执行项与边界

- 本轮 Windows 环境没有可用的 Docker daemon、`psql` 或 `pg_isready`，因此未重新执行 PostgreSQL 真实数据库集成测试、Compose、镜像和 k6；这些项目沿用第 7 节历史证据，CI 已继续保留真实 PostgreSQL 集成测试。
- 未执行浏览器人工交互验收；本轮验证了内嵌 HTML/SPA 路由和真实 API 冒烟，不等同于完整 WASM 浏览器业务闭环。
- SQLite 单机版仅支持单进程使用，不具备 PostgreSQL 多副本、主备或跨可用区高可用能力。
- 本轮未提交 Git；所有变更保留在工作区，提交由用户决定。

### 8.4 双击启动问题修复

初始单机二进制在未设置环境变量时默认选择 `server`，因缺少 `DATABASE_URL` 立即退出，表现为双击后窗口一闪而过。现改为：仅编译 `sqlite,embedded-web` 且未编译 `postgres` 时，默认 profile 为 `windows-single`；服务端构建仍默认 `server`。冒烟脚本不再设置 `JXC_PROFILE`，已直接验证默认启动路径。

### 8.5 SQLite 数据库目录调整

Windows 单机版默认 SQLite 路径由 `%LOCALAPPDATA%\JXC\jxc.db` 调整为 `jxc-server.exe` 同目录的 `jxc.db`。实现优先使用 `std::env::current_exe()` 的父目录，无法获取 exe 路径时回退到当前工作目录；显式 `SQLITE_PATH` 仍具有最高优先级。

新增 `sqlite_path_is_beside_the_executable` 回归测试。冒烟脚本将 exe 复制到隔离目录，清除 `JXC_PROFILE` 与 `SQLITE_PATH` 后启动，并断言 `jxc.db` 创建在 exe 同目录；本轮已通过。旧路径数据库不会自动迁移，已有数据需停机后通过 SQLite 在线备份或完整复制数据库及 `-wal`、`-shm` 文件切换。

当前工作区已有旧库已使用 SQLite `.backup` 迁移到 `D:\projects\JXC\target\release\jxc.db`，旧文件保持不变。迁移后 `PRAGMA integrity_check` 返回 `ok`，源库与目标库的完整 `.dump` 均为 370 行且逐行一致；新 exe 未设置 `SQLITE_PATH` 时已实际打开目标库并返回 `/health/ready=200`。

## 9. Windows 单机生产发布验收（0.1.1）

### 9.1 发布产物

- 版本：`0.1.1`，目标 `windows-x86_64-single`。
- 发布包：`target/release/jxc-windows-single-0.1.1`。
- 二进制：`jxc-server.exe`，大小 `14,675,968` 字节。
- SHA-256：`FC10BDA3B7D1F723C0AB42AF01036AAF4C526FFFB12392EE4B05EDA2B85C7CCE`。
- 清单：发布包内 `manifest.json`；打包后重新计算哈希并与清单比对一致。
- 生产安装目录：`C:\JXC`；生产二进制哈希与发布包一致。

### 9.2 本轮直接证据

| 项目 | 结果 | 证据 |
| --- | --- | --- |
| 格式与严格 Clippy | 退出码 0 | `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings` |
| 工作区测试 | 退出码 0；默认测试通过，2 个 PostgreSQL 测试按设计忽略 | `cargo test --workspace` |
| SQLite 集成 | 退出码 0；迁移、认证、修改密码、会话失效、租户隔离、库存与 Outbox 通过 | `cargo test -p jxc-infrastructure --no-default-features --features sqlite --test sqlite` |
| PowerShell 资产语法 | 退出码 0 | 安装、备份、恢复、迁移、看门狗和打包脚本解析检查 |
| Dioxus 与单二进制构建 | 退出码 0 | `scripts/package-windows-single.ps1 -Version 0.1.1` |
| 单二进制冒烟 | 退出码 0；默认数据库目录、内嵌 Web、SPA fallback、登录、权限、商品创建、修改密码、旧密码拒绝、新密码登录、在线备份通过 | `scripts/smoke-windows-single.ps1` |
| 生产升级 | 退出码 0；旧版先创建升级前备份，再替换二进制、任务和 Caddy 配置 | `C:\JXC\backups\pre-upgrade-20261129054418.db` |
| 本机 HTTPS | `https://localhost/health/ready` 与 `https://127.0.0.1/health/ready` 均返回 200 | 生产实例实测 |
| 局域网 HTTPS | `https://192.168.1.134/health/ready` 返回 200 | 生产实例实测 |
| 登录与 Cookie | HTTPS 登录返回 200，用户 `admin`、角色 `admin`；Cookie 包含 `Secure`、`HttpOnly`、`SameSite=Lax` | 生产 API 实测，密码未输出 |
| 在线备份与隔离恢复 | 最新备份 SHA-256 匹配清单，隔离恢复演练通过 | `C:\JXC\restore-drills\20261129054524\result.json` |
| 应用故障恢复 | 终止生产进程后 46 秒恢复，HTTPS ready 返回 200 | `C:\JXC\logs\watchdog.log` |
| Caddy 故障恢复 | 终止 Caddy 进程后 56 秒恢复，HTTPS ready 返回 200 | `C:\JXC\logs\watchdog.log` |
| 任务状态 | `JXCApp`、`Caddy` 运行；`JXCWatchdog`、`JXCBackup`、`JXCLogCleanup` 就绪 | Windows 任务计划程序 |

### 9.3 生产拓扑与待完成项

- 后端仅监听 `127.0.0.1:3000`；Caddy 2.11.9 提供本机与局域网 HTTPS，并反向代理到后端。
- `JXCWatchdog` 每分钟检查应用与 Caddy 的实际进程；`JXCBackup` 每日执行 SQLite 一致快照并生成 SHA-256 清单。
- 公网域名 HTTPS **尚未验收**：需要用户提供具体域名，并确认 DNS 指向本机公网 IP、云安全组放行 TCP 80/443 后，使用安装脚本的 `-Domain` 参数启用公共 CA。
- 初始管理员密码位于 `C:\JXC\initial-credentials.txt`，文件 ACL 已限制为当前用户、Administrators 和 SYSTEM。用户首次登录后应在“安全设置”修改密码，随后删除该文件；修改密码会使全部旧会话失效。
- 本方案是 Windows 单机高可用运维基线，不提供 SQLite 多主、跨机容灾或自动故障转移。

## 10. Windows 发布包内置 Caddy 验收（0.1.2）

### 10.1 发布产物

- 版本：`0.1.2`，目标 `windows-x86_64-single`。
- 发布包：`target/release/jxc-windows-single-0.1.2`。
- 应用：`jxc-server.exe`，大小 `16,550,400` 字节，SHA-256 `65845682FB9517BA7CFC300B964EBBF4EFDE26B346F3AF7D0E1CFB1F2D4FA49C`。
- 内置 Caddy：`caddy.exe`，版本 `2.11.9`，大小 `52,010,496` 字节，SHA-256 `2622E239C79DF700B0EB92CBD950D1EDEE365E155A7859F358F0E55F002DF591`。
- 许可证：`CADDY-LICENSE.txt`，SHA-256 `E6D3A80392DA92FF00CB4BCEA04C6754B3FE859866171F7D739F182FD4D27999`。
- 安装器优先使用包内 Caddy，并复制到安装目录；显式 `-CaddyBinary` 仍可指定系统安装版。看门狗未显式传路径时优先检查安装目录内的 `caddy.exe`。

### 10.2 本轮直接证据

| 项目 | 结果 | 证据 |
| --- | --- | --- |
| 格式与严格 Clippy | 退出码 0 | `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings` |
| 工作区测试 | 退出码 0；默认测试通过，2 个 PostgreSQL 测试按设计忽略 | `cargo test --workspace` |
| SQLite 集成 | 退出码 0 | `cargo test -p jxc-infrastructure --no-default-features --features sqlite --test sqlite` |
| PowerShell 资产语法 | 退出码 0 | 5 个部署脚本解析检查 |
| Dioxus 与单二进制构建 | 退出码 0 | `scripts/package-windows-single.ps1 -Version 0.1.2` |
| 单二进制冒烟 | 退出码 0 | `scripts/smoke-windows-single.ps1`，包含内嵌 Web、认证、修改密码、会话失效和在线备份 |
| 发布包完整性 | 应用、Caddy 和许可证 SHA-256 均与 `manifest.json` 一致 | 打包后重新计算哈希 |
| 包内 Caddy | 版本校验通过，`validate --adapter caddyfile` 返回 `Valid configuration` | 发布包内 `caddy.exe` 与 `Caddyfile` |
| 安装器 Caddy 选择 | 隔离 mock 测试通过；默认优先包内 Caddy，显式 `-CaddyBinary` 可覆盖 | `install-production.ps1` 参数选择阶段，未执行安装副作用 |
| 看门狗默认路径 | 隔离 mock 测试通过，选择发布包目录内 `caddy.exe` | `ensure-running.ps1 -InstallRoot <发布包目录>` |

### 10.3 部署边界

- 本轮只生成并校验发布包，没有升级当前 `C:\JXC` 生产实例；生产实例仍为 `0.1.1` 加系统 Caddy。
- 新机器解压完整发布包后无需提前安装 Caddy，直接运行安装脚本即可。
- 公网域名 HTTPS 仍待用户提供具体域名并完成 DNS、云安全组和公共 CA 验收。

## 11. 最新依赖、资源管理器侧栏与幂等加固（当前工作区）

### 11.1 实现结论

- 所有 workspace 直接依赖固定到本轮核对时的最新稳定版，`Cargo.lock` 同步更新；SQLx 0.9.1 决定 workspace 最低 Rust 版本为 1.94。
- 左侧栏改为资源管理器式分类树，支持资源/分类独立展开折叠、分类筛选和管理员右键新增、编辑、删除及同层相邻排序。
- 创建类幂等重放返回首次持久化实体；采购/销售提交和取消先识别重放，再在写事务内执行状态机。PostgreSQL 按租户和幂等键加事务咨询锁，SQLite 使用 `BEGIN IMMEDIATE`。
- 分类创建、更新、删除和排序在事务锁内基于最新树校验；父分类必须同类型且有效，禁止环，最大深度 16。删除仅允许无子分类且未被引用的空分类。

### 11.2 本轮直接证据

| 项目 | 结果 | 证据 |
| --- | --- | --- |
| 格式 | 退出码 0 | `cargo fmt --all -- --check` |
| 严格 Clippy | 退出码 0 | `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` |
| 工作区测试 | 退出码 0；41 项通过，3 项 PostgreSQL 测试按设计忽略 | `cargo test --workspace --all-features --locked` |
| SQLite 目录/幂等回归 | 退出码 0；7 项通过 | `cargo test -p jxc-infrastructure --no-default-features --features sqlite --test catalog --locked` |
| SQLite 仓储回归 | 退出码 0；1 项通过 | `cargo test -p jxc-infrastructure --no-default-features --features sqlite --test sqlite --locked` |
| PostgreSQL 测试目标 | 编译通过；2 项因未配置专用测试库而忽略 | `cargo test -p jxc-infrastructure --no-default-features --features postgres --test postgres --locked` |
| WASM 目标 | 退出码 0 | `cargo check -p jxc-web --target wasm32-unknown-unknown --locked` |
| Dioxus release | 退出码 0 | `dx build --platform web --release --package jxc-web` |
| 依赖审计 | 0 个漏洞；1 个 `chrono` 停止维护警告，RustSec 无修复版本 | `cargo audit` |
| 差异完整性 | 退出码 0；仅有 Git LF/CRLF 提示 | `git diff --check` |
| 浏览器管理员闭环 | 通过；侧栏折叠、分类创建/编辑/删除、同层相邻排序、分类导航与筛选均实测成功，控制台无 error | `target/browser-acceptance-01-login-sidebar.png` 至 `target/browser-acceptance-04-categories-deleted-empty.png` |
| 浏览器普通角色权限 | 通过；采购员可见分类树和商品筛选，右键菜单无分类写操作 | Browser 子代理实测 `purchaser` 账号；首次认证出现一次 401，相同凭证随后成功，最终控制台无 error/warning |
| Windows release 与冒烟 | 退出码 0；Dioxus、单二进制 release 构建和隔离 SQLite 冒烟通过 | `scripts/package-windows-single.ps1 -Version 0.1.2-latest.1` |
| Windows 发布包完整性 | 应用/Caddy 哈希与清单一致；Caddy 配置有效 | `target/release/jxc-windows-single-latest-acceptance`；应用 SHA-256 `694EB3FE3E2590075A05898E36C08CA3B1844BC068D289A440A877B657FF78FF`，大小 12,988,928 字节 |

### 11.3 当前阻塞与未验证项

- 未设置 `JXC_INFRA_TEST_DATABASE_URL` 或 `JXC_TEST_DATABASE_URL`，因此 PostgreSQL 矩阵和 API E2E 仅完成编译，未在真实数据库执行。
- 当前环境未安装 Docker，无法执行本轮 Compose、镜像和容器验收。
- PostgreSQL 真实库、API E2E、Docker 与性能验收仍需在具备相应依赖的 CI/验收环境执行；不得以本轮编译通过替代这些证据。

## 12. 通用基础资料脚手架与侧栏浮层验收（当前工作区）

### 12.1 实现结论

- 商品、仓库和往来单位保留通用强类型主档字段与分类树；增加多单位、通用业务属性、库存与税务参数、开票资料、信用和账期等字段，不将行业强属性混入通用表。
- 新增部门、员工、计量单位组、基础字典和系统参数的领域实体、应用服务、读端口、事务写端口、PostgreSQL/SQLite 适配与 REST API；创建类写入支持同幂等键重放首次持久化实体。
- 新增上线期初初始化：库存期初同时写入期初档案、库存余额和可审计流水；应收、应付、预收、预付按期初余额行持久化。初始化要求租户尚无业务库存/单据，并按租户加锁保证原子性与幂等。
- 食品行业采用独立 `food_product_profiles` 扩展表与租户级 `industry.food.enabled` 开关，默认关闭；批次、效期、产地、检疫能力仅作为可选档案配置，不污染通用商品主结构。
- 新租户 bootstrap 与已有租户迁移均回填 19 条通用字典和 5 条系统参数；SQLite 默认数据迁移歧义及重复 SQLx 迁移版本问题已修复。
- 基础资料分类树移除与“商品资料”“仓库资料”“往来单位”重复的“全部分类”入口，保留分类管理；收缩侧栏复用原子菜单 DOM，悬停或键盘聚焦时向右展开浮层，移动端使用底部浮层。

### 12.2 本轮直接证据

| 项目 | 命令/环境 | 结果 |
| --- | --- | --- |
| 格式 | Windows 工作区，`cargo fmt --all -- --check` | 退出码 0 |
| 严格 Clippy | `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` | 退出码 0 |
| 工作区测试 | `cargo test --workspace --all-features --locked` | 退出码 0；53 项通过，6 项 PostgreSQL 测试按设计忽略 |
| SQLite 基础设施矩阵 | 上述工作区测试中的 SQLite 测试目标 | 14 项通过，5 项 PostgreSQL 测试忽略；覆盖默认数据、迁移升级、基础配置幂等、食品扩展隔离、期初原子性和仓储/Outbox |
| Dioxus release | `dx build --platform web --release --package jxc-web` | 退出码 0；HTML、JS、WASM 生成 |
| Windows 单二进制 release | `scripts/build-windows-single.ps1` | 退出码 0；生成 `target/release/jxc-server.exe`，大小 16,975,872 字节 |
| Windows 隔离冒烟 | `scripts/smoke-windows-single.ps1 -Binary target/release/jxc-server.exe` | 退出码 0；验证内嵌 Web、SPA、认证、商品、5 条系统参数、19 条字典、食品扩展默认关闭、部门幂等重放、改密与 SQLite 在线备份 |
| 工作区完整性 | `git diff --check` | 退出码 0；仅有 Git LF/CRLF 提示 |

当前单二进制 SHA-256：`1B5336C414F3C82083F18D57F1A02FCFB41461D9D177C2EABDAB2C18C9F093D`。该产物是本轮 Dioxus 与 Windows release 构建结果；最新 PostgreSQL 测试-only 导入修复不改变生产代码或该二进制。

### 12.3 边界与未执行项

- 成本核算参数 `inventory.costing_method` 的默认移动加权平均、`fifo` 与 `specific` 已接入双端记账（`0050` 建立 `cost_layers` 层登记，FIFO 建层/跨层出库/反审核回层，个别计价按指定层出库，成本流水写入实际方法）；FIFO 调拨已按源仓实际成本流水逐层重建目标仓成本层。`monthly_average` 仍由 Task 12 收口；租户默认与物料级（SKU）覆盖审批已实现。商品负库存、库存管理及采购/销售属性也尚未全面接入所有单据与库存写路径。
- 食品批次、效期、产地和检疫能力当前用于扩展档案与后续业务校验边界，不等同于完整批次库存、效期预警或检疫流程；期初财务余额也不等同于完整财务总账。
- 未配置专用 PostgreSQL 测试库，因此 PostgreSQL 基础配置、食品扩展、期初和 API E2E 仅完成编译，未在本轮真实数据库执行。
- 本轮未执行 Docker/Compose、镜像、k6 和浏览器人工交互验收；上述项目不得以构建或单元测试通过替代。
- 本轮未执行 Git 提交，也未更新或重新部署生产实例；所有变更保留在工作区。

## 13. 双引擎重构当前证据（2026-12-16 校准）

> 第 1–12 节记录首版及各历史轮次的验收现场，其中“成本引擎未实现”“批次/效期未实现”“PG 未真实执行”等结论只代表对应历史时点。当前状态以本节和 [tasks.md](../.trae/specs/jxc-dual-engine-refactor/tasks.md) 为准；Task 18 整体仍未完成，本节不构成最终发布验收。

### 13.1 已完成的主要能力

- v2 迁移双端到 0043，具备旧库代际守卫、UUIDv7/UTC、Qty4/Price6/Money4/Rate6 定点值对象和 SQLite/PG 往返测试；旧订单、期初、价格策略仍保留 Decimal 历史边界。
- 物料/SKU 简易与标准创建、搜索、编辑、启停影响、合并、扫码、外部映射、主数据统一字段审计；旧商品创建/改名/单位/分类/参考价/图片/启停与删除已接入共享模型。
- 0036/0037 完成别名、条码、往来关系、PLU、价格策略与 goods/SKU 的可空关联及存量回填；应用层新建记录自动桥接。
- 批次库存、不可变数量/成本流水、移动平均成本、预占/释放/消耗、统一单据状态机、部分执行、并发幂等、旧订单经绑定写新账本、只读库存对账。
  - **AC-8 验收**：0026 双端迁移建立 `stocks`（INTEGER/NUMERIC 定点）、`stock_flows`（INSERT-ONLY + qty_after 重算）、`stock_cost_flows`（direction/method/reversed/is_estimated）；领域 `CostBalance`/`MovingAverageCosting` 覆盖加权入库、出库结转、最后一笔清尾差、零库存重入、负库存与来源成本覆盖（**costing 5/5**）。SQLite `SqliteStockLedger`（BEGIN IMMEDIATE + 版本校验）与 PG `PgStockLedger`（行锁 + numeric 定点映射）均在同一事务写数量/成本流水。`ledger_v2`、`ledger_pg_v2`、`stock_bill_v2`、`stock_bill_pg_v2`、`reservation_*` 验证 A/B 仓不同均价样例、出库/预占消耗后的数量/金额/单位成本与幂等重放精确到四位金额/六位成本（TR-8.1）。批次维度汇总专项由 8B 期初后出库联动补充；差异巡检零值由 `stock_reconciliation_v2` 锁定注入漂移并定位（TR-8.2）。
- 即时/在途调拨、盘点冻结/快照重算/盘盈成本策略、报损报溢、退货来源成本、采购短交结案、过期拦截/放行审计、临期站内通知与签名 Webhook。
- 仓库用户/角色授权并集、写隐含读和 SQL 层 scope 过滤；主数据审计与旧 `audit_logs` 分离。

### 13.2 2026-12-16 实测记录

| 检查 | 环境/命令范围 | 结果 |
| --- | --- | --- |
| 格式 | `cargo fmt --all -- --check` | 通过 |
| 架构边界 | `cargo test -p jxc-domain --test architecture_boundaries` | **4/4 通过**：内部依赖方向、业务层 IO 框架隔离、无引擎 feature 分支、组合根/维护 CLI 边界；已接入 CI |
| 严格 Clippy | `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 通过，0 warning |
| 领域测试 | `cargo test -p jxc-domain --lib` | 40/40 |
| 应用测试 | `cargo test -p jxc-application` | 15/15 |
| SQLite 基础设施 | `--no-default-features --features sqlite` 全量 | 所有测试目标通过；`goods_v2` 21/21 |
| SQLite HTTP | `goods_http_sqlite` / `stock_bill_http_sqlite` | 11/11、19/19（含共享 goods 删除、legacy 单独停用绑定保护与删除鉴权回归） |
| PG 主套件 | PG19，`jxc_infra_test`，`postgres -- --ignored --test-threads=1` | 16/16（含 Physical/Business 删除同键快照重放） |
| PG 库存/单据 | `stock_bill_pg_v2` 等 | 5/5；ledger、reservation、reconciliation、expiry、external mapping 各 1/1 |
| PG 其他 | food、schema generation（含新增并发迁移守卫）、foundation、opening | 各对应 ignored 场景通过；schema_generation 2/2；opening 1/1（0044 迁移后 bridge fixture + v2 账本断言） |
| 期初 v2 账本 | `opening` SQLite 全量 + v2 断言 | **4/4 通过**：stocks INTEGER 定点 qty/avg_cost/total_amount、stock_flows qty_after、stock_cost_flows direction/method/reversed、opening_stock_lines 解析 sku_id；PG 端 bridge fixture 同量断言 |
| 期间锁 | stock_bill execute closed_period_for_bill | 已加入 SQLite/PG 双端 execute（幂等重放不受影响）；accounting_periods status=closed 时拒绝新执行 |
| server PG E2E | `jxc-server --features postgres --test api_e2e -- --ignored`，真实双 server 副本 | **1/1 通过**：冷启动、登录/RBAC、幂等重放、并发状态/库存、v2 库存流水、跨租户 404 |
| PG 编译 | `--features postgres --tests` | 通过 |
| 差异检查 | `git diff --check` | 通过（仅 Git LF/CRLF 提示） |

本轮还修复了 goods Physical 删除的两个 FK 缺口：rename 历史别名不可清空、合并源 `merged_to_goods_id` 引用目标；双端 impact 均纳入阻断并返回明确冲突。对应 SQLite 与真实 PG 测试均通过。

**全量回归补充（最终代码复跑）**：`cargo test --workspace` 默认测试全部通过；SQLite 基础设施全目标通过（`goods_v2` 21/21）；SQLite HTTP `goods_http_sqlite` 11/11、`stock_bill_http_sqlite` 19/19、`expiry_notifications_http_sqlite` 1/1；PG 基础设施 11 个测试文件串行复跑共 **31 个 ignored 场景全部通过**；`api_e2e` 再次 1/1 通过。原始日志位于 `target/acceptance/final-*.log`。

**E2E 暴露并修复的三个问题**：

1. `api_e2e` 仍按首版创建未绑定商品并断言旧 `stock_balances/stock_movements`，已改为 `create_shared_goods=true`、读取 `product_sku_bindings`，并断言 `/api/v2/stocks` 与 `/api/v2/stock-flows`（入库 10、出库 4 后余量 6；并发后归零；3 条流水且 `quantity_after >= 0`）。
2. 两个 API 副本在空库并发冷启动时，generation 守卫可能在 0000 标记提交前看到 `_sqlx_migrations` 记录，误判为旧库。已将 PG 代际检查与迁移置于同一 `pg_advisory_xact_lock(1936029294, 2)`，迁移用 `run_direct` 在持锁事务内执行至提交；新增 `concurrent_postgres_migrations_and_generation_checks_agree_on_v2_database` 回归。
3. PG `/api/v2/stocks` 将 `stocks.version INTEGER` 直接按 i64 解码导致 500，已改为先读 i32 再转 i64。

### 13.3 尚未完成的验收与能力

- **Task 8B（期初）**：2026-12-17 收口。0044 + 0049 双端迁移支持 SKU/批次/效期与批次级唯一键；SQLite/PG OpeningWritePort 同时写旧表和新 stocks/stock_flows/stock_cost_flows；SQLite opening 8/8（v2 定点账本、同键重放、并发、成本连续、成本调整、不同批次、同 SKU 跨仓、空批次/效期）、PG opening 1/1（v2 账本断言）；Web 期初页可选已绑定 SKU 并录入批次/效期。往来期初的新伙伴报表边界未在 Task 13 导入向导范围内处理，仍需单独收口。
- **Task 10 剩余边界**：Task 10 范围内的退货来源成本与可退数量、成本调整单（adjust、零数量、目标均价与差额成本流水）、结账/反结账/期间查询 API、管理员写权限、反结账原因、同事务期间+统一审计、创建/状态/执行/到货/重算及旧订单入口的期间锁均已实现；0046/0047 双端迁移与 SQLite/PG 定向测试、真实 HTTP 历史月份场景通过。反审核已接通管理员服务与 `POST /api/stock-bills/{id}/reverse-execute`，在事务内按原成本精确回冲、恢复明细/单据状态、写审计，并支持同键幂等、已结账期间拦截及同仓/SKU/批次后续出库或成本调整拦截；SQLite 反审核 5/5、PG 场景通过、HTTP 21/21、双端对账及全量回归通过。因此 TR-10.1/10.2/10.3 在 Task 10 约定范围内已有完成证据；剩余是 AC-10 中 FIFO、个别计价、月度加权与月结，由 Task 11/12 完成，不能据此宣称 AC-10 全部通过。
- **Task 11（进行中）**：领域层 `CostingMethod`/`CostLayer`/`FifoCosting`/`SpecificCosting` 与 8 条纯领域测试完成；0050 双端 `cost_layers` 迁移、schema 断言 50；双端记账事务读取 `inventory.costing_method`，FIFO 入库建层、按层出库、一次出库多条成本流水、反审核撤销原成本流水后自动回层均通过 SQLite/PG 测试；默认移动加权路径未变。个别计价 ledger 层已接通：`LedgerEntry.cost_layer_id` 贯穿所有构造点，`specific` 出库按指定层用 `SpecificCosting::issue_at_layer`，缺层/耗尽 fail-closed，SQLite/PG 对等测试通过。单据执行请求/契约 DTO 已将可选 `cost_layer_id` 传到 `LedgerEntry`，PG 单据路径统一改用共享记账层；FIFO 调拨按源仓实际成本流水逐层重建目标仓成本层，双端端到端测试通过。Web 成本层选择已接通：新增只读 `GET /api/v2/cost-layers`（按仓库/SKU 列出未冲销余量，越权仓库返回 403），单据详情执行区按 SKU 加载成本层下拉，选择后随执行/到货请求发送 `cost_layer_id`，留空保持仓库策略；SQLite/PG 查询与真实 HTTP 鉴权场景通过。租户级计价方法变更审批已接通：修复 `SystemSetting::validate` 拒绝 `specific` 的矛盾；0051 双端 `costing_method_changes` 迁移（单租户单 pending、CAS 裁决）；应用服务校验生效日期不早于今天、批准时拦截已结账期间并写审批审计；账本按单据日期选已批准变更覆盖基线、历史不回溯；HTTP 端点与 Web 审批面板接通，SQLite/PG 与真实 HTTP 鉴权/期间场景通过。物料级（SKU）覆盖已接通：0052 双端迁移把审批表扩展到租户级/SKU 范围并新增 `cancel` 动作；提交时校验 SKU 归属、同范围 pending 唯一与取消前置条件，审批意见、已结账期间拦截和审计边界保持一致；账本按单据日期优先取 SKU 已批准覆盖，取消从生效日起回退租户级或基线，历史成本流水不回溯。SQLite/PG 专项各 5/5、HTTP 两个审批场景 2/2 通过；`monthly_average` 由 Task 12 收口，见下一条。
- **Task 12**：2026-12-17 完成。0053 双端迁移新增 `stock_cost_flows.closing_id`、`month_end_closings`、`month_end_adjustments` 与同范围活动月结唯一索引；`MonthlyAverageCosting` 以可供发出金额/数量计算月末单价，最后一笔出库承担尾差，原暂估流水不回写。月结按期间+仓库+SKU 走计算→复核→锁定→反结账状态机；锁定生成零数量 `adjust` 成本流水并用 `reference_id + source_line_key` 幂等防重，反结账在同一事务 CAS 改状态并冲销调整流水，之后可重新计算。会计期间关闭拦截写操作，所有月结写端点仅管理员可用并带审计。SQLite/PG schema 3/2、SQLite/PG 月结仓储各 1/1、领域 4/4、真实 HTTP 月结场景 1/1 通过；Web “库存管理 → 月结管理”页面可查看报告并执行动作。剩余：成本自动重算/修复不在本任务范围。
- **Task 13**：2026-12-17 完成。0054 双端迁移新增 `import_batch`/`import_staging`/`import_source_document`；领域层实现归一化、已确认映射优先、弱键评分、候选分差限制、人工队列与单位换算校验，人工确认回写映射表与批次统计。HTTP `/api/import-batches*` 与 Web 导入向导接通创建/追加/匹配/冲突/确认/核对/报告/回滚。修复了 PG 基准单位夹具、品牌缺失导致永远无法自动绑定、人工确认不回写统计、Matching→Verifying 状态迁移缺失，以及 `with-default-sku` 未建 `sku_units` 时候选单位为空的问题（双端回退到 SKU 单位与换算率）。验证：领域 5/5、SQLite/PG schema 3/2、SQLite/PG 导入仓储 1/1、真实 SQLite HTTP 向导 1/1、同文件 HTTP 12/12、workspace 全量测试与 Web 24/24 通过。TR-13.4 向导可用性证据达到 5/5（上传、映射、冲突、核对、回滚全程可操作）。
- **Task 14–15**：新价格表/BOM/序列号/自定义属性、日检告警/分区/SQLite→PG 迁移工具。
- **Task 16**：2026-12-18 收口。Web 导航与全部新 API 页面整合、桌面 1280×900 与 390×844 移动视口浏览器 E2E 完成；TR-16.1/16.2 通过，TR-16.3 自评 4/5 达到 threshold ≥4。边界：本轮为 CDP 设备模拟而非真实手机，导入冲突未在移动视口实操，到货确认由 Task 9 第七轮补做（见第 15 节），应用无 URL 路由故“无权限页面直达”以会话内直连 API + 菜单/组件守卫验证；详见第 14 节。
- **Task 17 / AC-17**：本条为 2026-12-16 时点记录（当时单 exe 干净目录/重启持久化待复验、Win7 仅交叉编译）。当前状态见第 16 节：单 exe 打包与冒烟已实测通过，Win7 实机已于 2026-12-20 按用户确认解除阻塞，Task 17 标记 completed。
- **Task 18**：本条为 2026-12-16 时点记录。当前状态见第 16 节：fmt/clippy/workspace 全量、架构边界 4/4、PG 基础设施与 server PG E2E、k6 大数据量基线、AC-1~AC-18 证据对照均已完成；Task 18 标记 completed，仅 Docker/Compose 保留为环境阻塞项。TR-18.3 独立复评与整改记录见 13.4。
- 本地 PG 测试连接串通过用户级 `JXC_INFRA_TEST_DATABASE_URL` 提供，只指向专用 `_test` 库；不得把测试重置指向 `jxc` 开发库或任何生产库。

### 13.4 TR-18.3 独立审查与整改记录

独立只读审查按 AC-18 的可读性、测试可维护性、文档与运维三个维度各 1–5 分评分，阈值为均值/总分达到 **4/5（12/15）**。

| 轮次 | 评分 | 主要结论 |
| --- | --- | --- |
| 首轮 | **3/5（9/15）**，未达标 | P0 无；共享 goods 删除会误伤其他旧商品；删除重放、恢复手册 v2 库存表、k6 种子披露不足。 |
| 复评 | **3/5（9/15）**，未达标 | 首轮问题基本修复，但共享保护误用 legacy `products.active`；删除入口管理员校验晚于副作用；API 默认值与验收计数失真。 |
| 终审 | **4/5（12/15），达到 threshold** | 可读性 4、测试可维护性 4、文档运维 4；上轮三项问题均关闭，无新 P0/P1。该评分仅指 TR-18.3；Task 18、性能与 Win7 的当前完成状态以第 16 节为准（Win7 与 Task 18 已于 2026-12-20 收口）。 |

已完成的可核实整改：

1. `delete_product` 首先执行管理员校验；同一 goods 下只要还有其他旧商品绑定（不再看 legacy active），就只在独立事务中清除当前商品的桥接与共享展示列，再停用该旧商品，不触碰 goods/SKU 或其他绑定。
2. 删除幂等记录在首次事务提交前保存 `(Goods, Vec<Sku>)` 快照；SQLite/PG 均在 goods 已删除/停用后支持同键重放。PG `response_json` 为 TEXT，按字符串解码。
3. 恢复手册补充 `stocks`、`stock_flows`、`stock_cost_flows`、`idempotency_records`、`outbox_events` 与 v2 对账；k6 明确标注缺少大数据量种子，现有脚本只能做小数据量冒烟，不能作为性能达标证据。
4. `docs/api.md` 更正 `create_shared_goods` 的 API 默认值为 false，并写明删除权限与共享绑定语义；本报告与 operations 的测试计数更新为 11/11、16/16、31 个 PG ignored 场景。

审查中指出的结构性质量差距仍然存在：SQLite/PG 仓储有大量近似重复实现，应用层共享删除编排仍会读取该租户全部绑定（第二轮已移除逐商品查询），跨“解绑 + 旧商品停用”仍是两个事务。这些不影响当前回归结论，但会限制可读性/可维护性评分，除非后续完成双端共享测试抽象与事务边界收敛。

## 14. Task 16 Web 导航、移动作业与视觉/交互回归（2026-12-18）

### 14.1 构建与视口证据

- `dx build --platform web --release --package jxc-web` 退出码 0；`cargo build -p jxc-server --no-default-features --features sqlite,embedded-web` 退出码 0。服务以独立 `.dev-data/task16/task16.db` 启动，`/health/ready` 与 `/` 均返回 200，内嵌资源为当次新哈希。
- 通过 IDE `BrowserCDP` 的 `Emulation.setDeviceMetricsOverride` 设置 `width=390, height=844, deviceScaleFactor=2, mobile=true`，并在页面已有的 `<meta name="viewport" content="width=device-width, initial-scale=1">` 下实测 `screen=390×844`、`outerWidth/Height=390×844`、`innerWidth≈391`、`innerHeight≈846`（DPR 换算取整），`matchMedia('(max-width:760px)').matches=true`。这解除了此前 `window.resizeTo` 只能改变外框、无法得到真实移动布局视口的阻塞。
- 桌面回归使用同一命令设置 `1280×900, mobile=false`：`.app-shell` 计算为 `grid-template-rows: 900px`、`grid-template-columns: 288px 992px`，侧栏高度 900px，主区正常。

### 14.2 本轮修复的两个真实缺陷

1. **移动侧栏坍塌**：`crates/web/src/styles.css` 的 760px 断点只改了 `grid-template-columns`，`.app-shell` 仍保留单行 `1fr`，导致侧栏计算高度只有 24px、表头/导航溢出且内容区覆盖导航，点击落入内容层。改为 `grid-template-rows: auto minmax(0, 1fr)`，导航最大高度调整为 `32vh`。修复后实测侧栏 365px、导航 270px、主区 479px，分组与二级菜单均可点击。
2. **库存余额读取旧表**：`库存查询 → 库存余额` 原调用 `/api/inventory/balances`（读 `stock_balances`），而单据执行写入 v2 `stocks`/`stock_flows`，导致采购入库后页面仍显示“暂无库存余额”。`crates/web/src/api.rs` 改为调用 `/api/v2/stocks`，并在满页时探测下一页驱动分页；`crates/web/src/inventory.rs` 改用 `StockBalanceV2Dto`，展示 SKU/仓库/批次/可用库存/成本金额，并常驻加载 SKU 列表用于编码显示。

### 14.3 浏览器走查记录（390×844 为主，桌面 1280×900 复核）

| 步骤 | 移动端实际操作与观察 | 证据 |
| --- | --- | --- |
| 登录 | 管理员登录成功，侧栏分组可展开；移动布局可见 | 快照 + 截图 |
| 主数据 | 基础资料 → 仓库资料新增 `WH1 / 主仓`；商品资料新增 `测试商品 / 500g / 件`，参考进价 `12.34`、售价 `18.50` | `GET /api/products` 返回 `sku=10000000`、价格字符串 `"12.34"/"18.50"`，无浮点 |
| 采购入库 | 新建 `purchase_in`，SKU `10000000`、数量 10、单价 12.34 → 提交 → 审核 → 执行记账 | 单据 `closed`，`total_amount=123.4000`；余额页 `10000000 / 主仓 / 无批次 / 10.0000 / 123.4000` |
| 库存盘点 | 新建 `check` 单 → 提交 → 审核 → 实盘数量填 8，页面即时显示“盘亏 -2” → 提交盘点 | 单据 `closed`，明细 `已执行 10.0000 / 实盘 8.0000 / 盘亏 -2`；余额降至 `8.0000 / 98.7200` |
| 销售出库 | 新建 `sale_out`，数量 2、单价 18.50 → 提交 → 审核 → 执行记账 | 余额降至 `6.0000 / 74.0400`，`average_cost=12.340000` |
| 成本/导入 | 单据详情显示成本单价/成本金额；系统设置 → 数据导入页正常加载批次表头与空态 | 页面文本；本轮没有导入批次，冲突确认未触发 |
| 定点与错误 | SKU 资料 → 图片与参考价：参考进价输入 `1.234567890123` 与 `99999999999999999999` 分别保存 | 表单内显示“单价最多支持 6 位小数；超出精度的值必须先由调用方明确处理”和“单价超出 i64 定点存储范围” |
| 越权检查 | 退出后用仓储角色 `wh_user` 登录（测试库直接插入用户，产品当前无建用户 API/页面） | 菜单无采购/销售及管理员专属项；直接请求 `/api/v2/master-data-audits` 返回 `403 {"code":"FORBIDDEN","message":"当前角色无权执行该操作"}` 且零数据；`/api/auth/me` 返回 `role=warehouse` |
| 控制台 | 全量走查后读取浏览器控制台 | 仅有一次预期的 403（越权探测）与 IDE 注入日志，无前端运行时错误 |

### 14.4 结论与边界

- TR-16.1：通过。管理员在 390×844 与 1280×900 均完成登录、商品查询、采购/盘点/销售单据的审核与执行、库存余额查看；仓储角色直连管理员资源返回 403 且不泄露数据。
- TR-16.2：通过。金额/数量均为字符串输入 + `Decimal` 解析，前端无 `f64` 业务运算；超精度、超范围错误在表单附近可见，API 错误统一进入 `alert error`。
- TR-16.3：自评 **4/5**，达到 threshold ≥4，不评 5/5。理由：核心走查、差异反馈、移动端审核与截图证据齐备；但本轮使用 CDP 设备模拟而非真实手机，截图受 IDE 可见视口限制只能覆盖部分区域，导入冲突确认未在移动视口实操（在途到货确认已于第 15 节补做），应用无 URL 路由，所以“无权限页面直达”以会话内直接 API 请求 + 菜单/组件守卫验证，而非输入管理员页面 URL。
- 验证命令全部通过：`cargo fmt --all -- --check`、`cargo check --workspace --all-features`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo test --workspace --all-features`、`git diff --check`。PG ignored 场景仍需专用测试库，本轮未重复执行。
- 环境清理：临时服务与浏览器会话在登记证据后停止；`.dev-data/task16` 为可重建的开发目录。

## 15. Task 9 到货确认与通知中心 390×844 移动验收（2026-12-18）

### 15.1 构建、视口与数据
- 使用最终构建的 `dx build --platform web --release --package jxc-web` 与 `cargo build -p jxc-server --no-default-features --features sqlite,embedded-web`（均退出码 0）产物，在独立新库 `.dev-data/task9/task9.db` 启动 `sqlite,embedded-web` 服务，`/health/ready` 返回 `{"status":"ready"}`。
- `BrowserCDP Emulation.setDeviceMetricsOverride` 设 `width=390, height=844, deviceScaleFactor=2, mobile=true`，实测 `innerWidth=390`、`innerHeight=844`、`screen=390×844`、`devicePixelRatio≈2`、`matchMedia('(max-width:760px)').matches=true`。
- 通过 API 准备：源/在途/目标 3 仓、商品 `T9-G`/SKU `T9-SKU`、默认在途仓设置；源仓采购入库 10，创建在途调拨 6 并审核、发货至 `executing`。

### 15.2 移动走查记录
| 场景 | 390×844 视口操作 | 结果 |
| --- | --- | --- |
| 单据筛选 | 库存单据页选“类型=库存调拨、状态=执行中” | 定位 `SB-transfer-PO-01a287c7-41AABC11C6CD`（执行中、¥15.0000） |
| 部分到货 | 详情页录入本次到货 4，点“确认到货” | 单据 v3→v4 仍执行中；在途仓 6→2、目标仓 6→10、源仓 8 |
| 短交核销 | 点“到货并核销差额”核销剩余 2 | 单据 v4→v5 `closed`；在途仓 2→0、目标仓 10、成本均价 2.5 连续 |
| 通知角标 | 临期 2026-12-23 批次入库后“立即扫描” | 顶部出现“效期通知 1”角标；预警卡片显示 SKU/批次/剩余 5 天/账面可用 5.0000 |
| 处理闭环 | 填处理说明并“保存处理结果” | 角标归零，API `status=handled`、`handled_by=系统管理员`、`handle_remark` 与审计写入 |
| 控制台 | 全程 error 级别 | 0 条 |

### 15.3 结论
- **TR-9.4：4/5**（scale 1-5，threshold ≥4，达标）。超越锚点 1（移动端可录入到货、完成部分到货与短交核销）与锚点 3（到货进度/三仓余额/单据状态/通知未读→处理均有差异反馈），接近锚点 5（全流程移动端可点、审核/反审核/放行可见）。未评 5 的边界：CDP 设备模拟而非真实手机、无 URL 路由按菜单进入、短交由“核销差额”按钮完成而非独立差额输入。
- Task 9 由 `in_progress` 转为 `completed`；TR-9.1/9.2/9.3 既有多轮证据保留。临时服务与浏览器会话在登记后停止，`.dev-data/task9` 为可重建开发目录。

## 16. Task 17 / Task 18 收口验收（2026-12-18）

### 16.1 本轮全量基线（TR-18.1 / TR-18.2）

在仓库根目录 Git Bash 实际执行，退出码均为 0，原始输出留存于 `target/acceptance/final-20261218-*.log`：

| 命令 | 结果 | 日志 |
| --- | --- | --- |
| `cargo fmt --all -- --check` | 通过（0） | `final-20261218-fmt.log` |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 通过（0） | `final-20261218-clippy.log` |
| `cargo test --workspace --all-features` | 通过（0） | `final-20261218-workspace-tests.log` |
| `cargo test -p jxc-domain --test architecture_boundaries -- --test-threads=1` | 4/4 通过 | `final-20261218-architecture.log` |
| `git diff --check` | 通过（0） | `final-20261218-diffcheck.log` |

架构边界 4 项（依赖六边形方向、业务层不依赖 IO 框架、业务层无引擎 feature 分支、仅组合根与维护 CLI 使用数据库适配器）全部通过，AC-1 的自动化检查保持有效。

### 16.2 Task 17 单文件打包与冒烟（TR-17.1 / TR-17.3）

**构建与打包**：`scripts/package-windows-single.ps1 -Version 0.1.2` 退出码 0（日志 `final-20261218-package.log`），内部按序完成 `dx build --platform web --release` → `cargo build --release --locked --no-default-features --features sqlite,embedded-web` → `smoke-windows-single.ps1` → 生成发布包与 `manifest.json`。产物：`target/release/jxc-windows-single-0.1.2/`（jxc-server.exe 70,171,136 字节 + caddy.exe + 4 个部署脚本 + Caddyfile + README + CADDY-LICENSE + manifest.json）。

**哈希**：JXC exe SHA-256 `8F374E7BD9282CD17C5D61562385F9C318E3B2DF699D086D4291BAE605A5944D`（包内 exe 实测与 manifest 一致）；Caddy v2.11.9 SHA-256 `2622E239C79DF700B0EB92CBD950D1EDEE365E155A7859F358F0E55F002DF591`（与脚本期望值一致）。

**干净目录冒烟（TR-17.1）**：把发布包 exe 复制到**项目树外**的 `%TEMP%\jxc-package-verify-20261218`（仅一个 exe，无 `.env`、无数据库），以最小环境变量启动（不显式设 `JXC_PROFILE`，验证默认 profile 落为 windows-single）。实测：
- `/health/ready` 返回 `{"status":"ready"}`；exe 同目录自动创建 `jxc.db`。
- 内嵌首页 200 且为完整 HTML；首页引用的 `/./assets/jxc-web-*.js` 实测 200 / 61,940 字节（真实 JS 资源，非 SPA 回退）。
- 管理员登录成功、`/api/auth/permissions` 四项权限均为 true。
- **重启持久化**：首次启动建仓库 `SMOKE-WH` 并写入；停止进程后用同一干净目录同一密码重启，仓库列表仍含 `SMOKE-WH`，登录与读回正常。
- `scripts/smoke-windows-single.ps1` 独立运行退出码 0（日志 `final-20261218-smoke-single.log`），覆盖内嵌 Web、SPA fallback、登录、权限、商品创建、改密、旧密码失效、新密码登录、在线备份。

**发布文档命令（TR-17.3）**：`docs/operations.md` 第 2.1、8、9 节登记的 `package-windows-single.ps1`、`smoke-windows-single.ps1`、`build-windows-single.ps1` 均在本机按序实际执行成功；`release-package.cmd` 为其批处理入口，等价路径已覆盖。

**本轮修复的脚本缺陷**（均为实测暴露、非产品代码）：
1. `scripts/build-windows-single.ps1`：Windows PowerShell 5.1 在 `$ErrorActionPreference='Stop'` 下把 dx/cargo 写往 stderr 的正常进度当终止错误，导致构建成功却报失败。改为 `Invoke-Native` 在调用期间临时降级为 `Continue`，始终以 `$LASTEXITCODE` 判定。
2. `scripts/smoke-windows-single.ps1`：`Remove-Item Env:\*` 在受限 shell 下被安全删除策略拦截，改用 `$env:X = $null`；默认系统设置断言由精确 `=5` 改为下限 `>=9`（设置目录已扩展到 9 项）。

### 16.3 AC-1 ~ AC-18 证据对照

证据来源为 `tasks.md` 各 Task 的收口登记与 `docs/acceptance-report.md` 第 7–15 节的历史实测记录；本轮新增证据见 16.1/16.2。标注"历史证据"者表示由对应 Task 完成时留下、本轮未重跑但全量基线未发现回归。

| AC | 主题 | 状态 | 主要证据 |
| --- | --- | --- | --- |
| AC-1 | 分层与依赖方向 | 通过 | 本轮架构边界 4/4 + `cargo check --workspace`（16.1）；TR-18.2 历史检查 |
| AC-2 | UUIDv7 与 UTC | 通过 | Task 3 完成登记 + 领域/双端测试（历史证据，tasks.md Task 3） |
| AC-3 | 定点数与金额不变量 | 通过 | Task 3/8 完成登记 + 成本/值对象边界测试（历史证据） |
| AC-4 | 物料/SKU 与主数据 | 通过 | Task 4/5 完成登记 + HTTP 双轨/SQLite/PG 回归（历史证据） |
| AC-5 | 多仓与 SQL 层数据权限 | 通过 | Task 4/6 完成登记 + 双端授权/API 越权测试（历史证据；Web 403 复核见第 14 节） |
| AC-6 | 批次库存、预占、追加流水 | 通过 | Task 6/9 完成登记 + 并发/约束/重算测试（历史证据） |
| AC-7 | 单据状态机与幂等 | 通过 | Task 7/10 完成登记 + 状态机/幂等/并发 E2E（历史证据） |
| AC-8 | 按仓移动加权平均 | 通过 | 第 7 节 AC-8 验收记录 + Task 8A 双端证据（历史证据） |
| AC-9 | 调拨/盘点/报损/效期闭环 | 通过 | 第 15 节 TR-9.4 4/5 + Task 9 七轮证据 |
| AC-10 | FIFO/个别计价/月度加权 | 通过 | Task 11/12 完成登记 + 成本矩阵/月结报告（历史证据） |
| AC-11 | 外部映射/匹配/导入批次 | 通过 | Task 13 完成登记 + 导入 E2E/回滚（历史证据） |
| AC-12 | 价格/BOM/序列号/自定义属性 | 通过 | Task 14 完成登记 + 四层双端/HTTP/Web（历史证据） |
| AC-13 | SQLite/PG 语义一致 | 通过 | Task 15 完成登记 + 双端 30+ ignored 场景串行（历史证据）；本轮 workspace 全量绿 |
| AC-14 | 一致性巡检与升级迁移 | 通过 | 第 9 节 Task 15 演练记录 + Task 8/10/15 证据（历史证据） |
| AC-15 | 安全与旧库保护 | 通过 | Task 1/4 完成登记 + API 安全/旧库启动测试（历史证据） |
| AC-16 | 完整 Web 工作流 | 通过（4/5） | 第 14 节 TR-16.3 4/5 + 第 15 节 TR-9.4 4/5，均达阈值 |
| AC-17 | 单文件与 Windows 7 交付 | **通过** | 单 exe 干净目录、重启持久化、SHA-256、发布命令本轮通过（16.2）；Win7 SP1 x64 实机核心流程（登录/入库/出库/重启查询）按用户确认已在另一台真机实测通过（2026-12-20），见 16.4；原始 E1–E12 证据由用户方留存，本仓库不虚构具体数值 |
| AC-18 | 工程质量与交付文档 | **通过（4/5）** | TR-18.3 终审 4/5（第 13.4 节）+ 本轮全量基线；k6 大数据量已实测达标（`docs/k6-large-data-report.md`）；Win7 发布验收已按用户确认解除（2026-12-20）；Docker/Compose 仍为环境阻塞项、不宣称已验证，见 16.4 |

### 16.4 Blocked 与未完成验收项（如实登记，不宣称通过）

- **Win7 SP1 x64 实机（TR-17.2 / AC-17）——已解除（2026-12-20）**：用户确认 Win7 实机验收已在另一台真机实测通过，覆盖 AC-17 / NFR-6 / NFR-8 规定的单 exe 在 Win7 SP1 x64 上启动、登录、至少一次入库、一次出库、重启后数据可读及浏览器核心流程。按用户选定的"按用户确认登记"口径，本项验收状态记为通过；原始 E1–E12 证据（系统版本、补丁列表、浏览器版本、exe SHA-256、PE 导入表检查、操作日志/截图）由用户方离线留存，本仓库不虚构具体数值。本机仍为 Windows 10 专业版 10.0.19045，`scripts/build-win7-x64.ps1`、`scripts/check-win7-imports.ps1` 保留；如需对外出具正式证据包，按 `docs/verification-win7.md` §5 清单补齐后归档。
- **Docker/Compose 发布形态（Task 18）**：本机无 `docker` 命令，无法执行镜像构建、Compose 启动与容器冒烟。保留为环境阻塞项。
- **大数据量 k6 / EXPLAIN 性能基线（Task 18）——已解除（2026-12-18）**：本机原无 `k6`；本轮从 `dl.k6.io` 解出 k6 v2.4.0（置于 `.tools/k6/k6.exe`，未提交），补 `tests/k6/seed-large.sql`（100 租户 / 1 万商品 / 10 万流水）并在专用库 `jxc_perf_test` 实际执行 `smoke.js`/`read.js`/`write.js`/`baseline.js` 四个脚本，全部退出码 0、阈值通过（baseline 读 P95 26.87ms、写 P95 35.41ms、失败率 0%，1447/1447 check），附 EXPLAIN 证据。详见 `docs/k6-large-data-report.md` 与 `target/acceptance/k6-*.log`。边界：环境为本机 Windows 单副本，与第 6 节约定的 WSL2/API 双副本拓扑不同，数值不作跨环境等同结论。最小可跑脚本与说明见 `docs/operations.md` 第 6.1 节。
- **PG 物理备份/恢复演练、月结巡检、"已审核单据 vs 执行/成本流水"维度**：沿用 Task 15 边界，本机演练缺客户端/未纳入本轮范围。
