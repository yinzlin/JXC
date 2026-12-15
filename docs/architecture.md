# 架构方案

> 校准日期：2026-12-16。本文描述当前主干；首版旧商品/库存链路与 v2 双引擎模型并存，迁移版本已到 0043。逐任务完成证据见 [双引擎重构任务清单](../.trae/specs/jxc-dual-engine-refactor/tasks.md)。

## 1. 总体形态

首版采用模块化单体：一个 Axum 进程内按身份、基础资料、采购、销售、库存、事件模块拆分。模块共享部署单元和数据库事务，但通过应用层用例、领域事件和出站端口协作。服务端形态使用 PostgreSQL，Windows 单机形态使用 SQLite；未来需要独立扩容时，可按应用层边界拆分，而不改变领域规则。

```text
Dioxus Web ──HTTP──> Axum Server ──> Application ──> Domain
                         │                │             │
                         └── Infrastructure ────────────┘
                                   │
                    PostgreSQL（server）或 SQLite（single）
                                   │
                         可选 Redis（仅 server 限流）
```

依赖规则：

- `web/server → application → domain`。
- `infrastructure → domain/application ports`，实现 PostgreSQL/SQLite 仓储与写端口、迁移、数据库健康、管理员初始化、Outbox、Redis/本地限流和 Argon2。
- `jxc-server/src/composition.rs` 是组合根，根据 Cargo features 与 `JXC_PROFILE` 组装适配器；HTTP handler 与用例不感知数据库类型。
- 内嵌 Web 是传入适配器：`build.rs` 在编译期嵌入 Dioxus release 资源，`web.rs` 在运行时提供静态文件与 SPA fallback。
- 适配器在启动时参数化选择，不进行运行时 DLL 热插拔。
- `domain` 不依赖 Axum、SQLx、Redis 或 Dioxus。
- `contracts` 只保存传输 DTO、响应信封和错误码，不承载领域规则。
- 行业扩展依赖应用层和领域层公开接口，不直接写库存表。

## 2. Workspace

| Crate | 职责 |
| --- | --- |
| `jxc-domain` | 聚合、状态机、值对象、领域事件、仓储端口 |
| `jxc-application` | 用例编排、权限、事务边界调用、策略、Outbox 分发 |
| `jxc-contracts` | 前后端共享 DTO、分页、错误码 |
| `jxc-infrastructure` | PostgreSQL/SQLite 仓储与写适配器、迁移、Outbox、Redis/本地限流、Argon2 |
| `jxc-server` | 路由、中间件、配置、依赖组装、启动入口 |
| `jxc-web` | Dioxus 页面、API 客户端、权限菜单 |
| `jxc-sample-industry` | 最小编译期行业扩展示例 |

## 3. 请求链路

1. `request_context_middleware` 生成或校验 `X-Request-ID`，限制长度并拒绝控制字符。
2. 限流中间件按客户端 IP 和登录/读/写分类限流，并应用分类超时和并发上限。
3. 认证中间件校验 HttpOnly Session Cookie，构造 `ActorContext`。
4. Handler 只解析 DTO 和调用应用服务；租户 ID 来自会话，不信任请求体。
5. 应用服务执行 RBAC、领域校验和用例编排。
6. Infrastructure 在 PostgreSQL 或 SQLite 事务中完成幂等记录、业务写入、库存台账和 Outbox。
7. 响应返回统一信封和 `X-Request-ID`；结构化日志串联请求、租户和用户。

健康检查 `/health/live` 不访问数据库；`/health/ready` 通过 `DatabaseHealth` 端口对当前适配器执行 `SELECT 1`。认证与限流只作用于 `/api`，静态 Web 和健康检查不经过认证。服务支持 Ctrl-C 与 Linux `SIGTERM` 优雅停机，前端 API 客户端设置 15 秒超时。

## 4. 数据与一致性

- 所有业务表包含 `tenant_id`；仓储查询强制绑定租户。
- 公司档案保存在 `company_profiles`，以 `tenant_id` 为主键；公司名称与 `tenants.name` 在同一事务同步，租户身份表不承载详细联系信息。
- SKU、仓库编码、单据编号和幂等键均有租户内唯一约束。
- 商品、仓库、往来单位默认安全停用，保留历史引用；v2 物料删除由 `goods_delete_impact` 区分 Physical（零业务引用）与 Business（存在历史引用，停用 goods/SKU）。`source='rename'` 别名和已合并源物料的合并指针属于不可清空引用，会阻止目标物料物理删除。
- 采购/销售状态变更使用数据库行锁和预期状态校验，避免并发覆盖。
- v2 库存按 `tenant_id + warehouse_id + sku_id + batch_no` 管理库存行；PG 使用行锁，SQLite 使用 `BEGIN IMMEDIATE`，多 SKU 按稳定顺序加锁。旧 `stock_balances` 仅保留给尚未切换的手工调整等兼容路径。
- 服务端通过行锁和约束保证并发正确性；SQLite 写事务使用 `BEGIN IMMEDIATE` 获取写锁，开启 WAL、外键和 busy timeout，仅用于单进程单机部署。
- PostgreSQL 与 SQLite 均以数据库约束保证 v2 `stock_flows` 只能追加；`stock_cost_flows` 只允许冲销标记，旧 `stock_movements` 的追加触发器继续保留。
- 幂等记录与业务写入同事务；创建、更新、提交、审核、执行、出入库、调整、合并、绑定等写操作均要求 8–128 字符 `Idempotency-Key`。0039 起幂等记录可保存首次响应快照，重放返回首次 DTO。
- PostgreSQL 按 `(tenant_id, idempotency_key)` 获取事务咨询锁，避免并发同键创建因随机实体 ID 误判冲突；SQLite 由 `BEGIN IMMEDIATE` 串行化写事务。
- 分类树写操作按租户和分类类型串行化：PostgreSQL 使用事务咨询锁，SQLite 使用写锁。锁内重新加载最新分类树，校验父节点、环和 16 层深度后再提交；排序只交换同层相邻节点。
- 主数据审计差异（0041–0043）在物料/SKU 及旧主数据业务事务内写入 `master_data_audit_log`，不可更新/删除；旧 `audit_logs` 的 best-effort 行为仍用于部分系统与库存/效期审计，两者不能混为同一套审计。

## 5. 三高措施

### 高并发

Tokio 异步 I/O、数据库连接池、有界分页、列表批量加载明细、稳定排序、分类限流/超时/并发上限。库存正确性依赖数据库事务和约束，不依赖 Redis。

### 高可用

服务端通过无状态 API、双副本 Compose、独立迁移任务、持久化卷、每日备份、至少一次 Outbox 投递、稳定事件 ID、Redis 快速失败和本地限流回退实现高可用；生产 API 设置 `RUN_MIGRATIONS=false`。单机版以 SQLite WAL、自动迁移、备份与进程托管实现可用性，但不宣称具备服务端多副本或数据库主备能力。

### 高性能

复合索引覆盖租户、SKU、仓库、单据状态和业务时间；v2 库存列表直接读取 `stocks`，流水查询读取不可变 `stock_flows`，只读对账在应用层以 i128 聚合。SQLx 动态查询使用绑定参数，不拼接用户输入。性能门槛为读 P95 ≤ 300ms、写 P95 ≤ 500ms、错误率 < 0.1%，必须结合约定数据量和硬件通过 k6 验证；当前尚无完整性能验收证据。

## 6. 安全边界

- Argon2 密码哈希；会话令牌只保存 SHA-256 哈希。
- Cookie 使用 `HttpOnly; SameSite=Lax`，生产启用 `Secure`。
- RBAC 区分管理员、仓库操作员、销售和采购；接口权限是最终依据，菜单隐藏只是体验优化。
- CORS 仅允许配置的单一前端 Origin，并允许凭据。
- 行业扩展统一使用正式扩展表，通过数据库约束、索引和迁移维护行业字段，不使用通用 metadata 字段。
- 日志和审计不记录密码、Session Cookie 或令牌。
