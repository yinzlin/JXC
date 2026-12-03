# 08 服务端 HTTP 层（jxc-server）

服务端是基于 Axum 的 HTTP 边界：解析请求、认证、限流、调用应用服务、统一响应与错误、提供内嵌静态资源。

## 1. 启动流程

[main.rs](../../crates/server/src/main.rs)：

```text
main()
├─ 若启用 sqlite feature，先解析子命令
│   ├─ backup ... → backup::run
│   └─ import ... → importer::run
├─ dotenvy::dotenv()
├─ init_tracing()（RUST_LOG，默认 info）
├─ Config::from_env()（含 validate）
├─ composition::build(&config)
│   └─ 返回 None 表示 MIGRATE_ONLY 已执行完毕，直接退出
├─ routes::router(state, frontend_origin)
├─ 若 WEB_MODE=embedded → web::embed(router)
├─ TcpListener::bind(host:port)
└─ axum::serve(...).with_graceful_shutdown(...)
```

优雅停机：Unix 监听 `SIGTERM` 与 Ctrl-C，其他平台监听 Ctrl-C。

子命令（仅 `sqlite` feature 编译时可用）：

| 命令 | 作用 |
| --- | --- |
| `jxc-server.exe backup --database <jxc.db> --output <backup.db>` | SQLite 在线备份，目标必须不存在 |
| `jxc-server.exe import --tenant <uuid> --file <data.json> [--database <jxc.db>]` | 跨租户导入 |

## 2. 配置

[config.rs](../../crates/server/src/config.rs)

| 枚举 | 取值 | 说明 |
| --- | --- | --- |
| `Profile` | `Server` / `WindowsSingle` | `JXC_PROFILE`；默认由编译 features 推断 |
| `WebMode` | `External` / `Embedded` | `WEB_MODE`；单机强制 `embedded` |
| `RateLimitMode` | `Local` / `Redis` | `RATE_LIMIT_MODE`；单机强制 `local` |

环境变量：

| 变量 | 默认 | 说明 |
| --- | --- | --- |
| `JXC_PROFILE` | 编译特征推断 | `server` 或 `windows-single` |
| `DATABASE_URL` | 无 | 服务端必填 |
| `DATABASE_MAX_CONNECTIONS` | server 20 / single 4 | 连接池上限 |
| `SQLITE_PATH` | exe 同目录 `jxc.db` | 单机数据库路径；父目录自动创建 |
| `REDIS_URL` | 无 | 配置后默认使用 Redis 限流 |
| `REDIS_MAX_CONNECTIONS` | 16 | Redis 连接数 |
| `RATE_LIMIT_MODE` | 有 Redis 则 redis，否则 local | 单机必须 local |
| `WEB_MODE` | server external / single embedded | Web 资源来源 |
| `RUN_MIGRATIONS` | true | 生产建议独立迁移任务 |
| `MIGRATE_ONLY` | false | 迁移后退出 |
| `HOST` | server `0.0.0.0` / single `127.0.0.1` | 监听地址 |
| `PORT` | 3000 | 监听端口 |
| `FRONTEND_ORIGIN` | `http://127.0.0.1:3000` | CORS 允许的唯一 Origin |
| `COOKIE_SECURE` | false | Cookie `Secure` 标志 |
| `SESSION_TTL_HOURS` | 12 | 会话有效期 |
| `BOOTSTRAP_TENANT_NAME` | 默认租户 | 空库初始化租户名 |
| `BOOTSTRAP_ADMIN_USERNAME` | admin | 空库管理员用户名 |
| `BOOTSTRAP_ADMIN_PASSWORD` | admin12345 | 空库管理员密码，生产必须改 |
| `RUST_LOG` | info | 日志过滤 |

`Config` 的 `Debug` 实现会脱敏 `DATABASE_URL` 与 `REDIS_URL`。启动校验包括：

- server 必须有 `DATABASE_URL`；embedded 需要编译 `embedded-web`。
- windows-single 必须能确定 SQLite 路径、必须 `embedded`、必须 `local` 限流。
- Redis 模式必须有 `REDIS_URL` 且编译 `redis` feature。

## 3. 组合根与 AppState

[composition.rs](../../crates/server/src/composition.rs) 是所有装配的唯一位置：

| 步骤 | PostgreSQL | SQLite |
| --- | --- | --- |
| 连接池 | `PgPoolOptions`，acquire_timeout 5s | `SqliteConnectOptions`，WAL/FK/busy_timeout |
| 迁移 | `PgMigrator` | `SqliteMigrator` |
| 管理员初始化 | `PgAdminBootstrap` | `SqliteAdminBootstrap` |
| 读仓储 | `PgRepositories` | `SqliteRepositories` |
| 写适配器 | `Pg*Writer` | `Sqlite*Writer` |
| SKU | `PgSkuGenerator` | `SqliteSkuGenerator` |
| Outbox | `PgOutboxRepository` | `SqliteOutboxRepository` |

`assemble_state` 构造服务并注入：

- `DefaultDocumentNumberGenerator`
- `DefaultPriceStrategy`
- `SkuGenerator`
- `Argon2PasswordHasher`
- 限流器（Redis 失败回退本地）

后台任务：

- `spawn_outbox`：每秒 `dispatch_once()`，注册 `SalesShippedTracingHandler`。
- `spawn_session_cleanup`：每小时清理过期会话。

[state.rs](../../crates/server/src/state.rs) 中 `AppState` 持有所有服务与共享依赖，`Clone` 通过 `Arc` 复制。

## 4. 路由

[routes.rs](../../crates/server/src/routes.rs)

```text
Router
├─ GET  /health/live
├─ GET  /health/ready
└─ /api
   ├─ /auth/*            login/logout/me/permissions/password
   ├─ /products/*        商品 CRUD、单位、别名、展示别名
   ├─ /warehouses/*      仓库 CRUD、别名、展示别名
   ├─ /partners/*        往来单位 CRUD、别名、展示别名
   ├─ /purchase-orders/* 列表/创建/详情/submit/cancel/receive
   ├─ /sales-orders/*    列表/创建/详情/submit/cancel/ship
   ├─ /{product|warehouse|partner}-categories  分类树、reorder、CRUD
   ├─ /product-partner-links                   报价/供货关系
   ├─ /inventory/{balances|movements|adjustments}
   ├─ /opening-initialization
   ├─ /company
   ├─ /departments、/employees、/unit-groups、/dictionaries
   ├─ /settings、/settings/{key}
   ├─ /sku-sequence
   └─ /foundation/{options|food-extension|food-extension/products/{id}}
```

完整的请求/响应字段与权限矩阵见 [API 约定](../api.md)。

## 5. 中间件顺序

外层到内层：

```text
CORS
→ TraceLayer
→ 全局 TimeoutLayer(15s, 504)
→ ConcurrencyLimitLayer(256)
→ request_context_middleware（X-Request-ID）
→ /api 限流中间件（分类限流 + 信号量 + 分类超时）
→ auth_middleware（Cookie 会话）
→ Handler
```

`DefaultBodyLimit` 为 8 MiB。

### request_context_middleware

- 读取 `X-Request-ID`：非空、≤128 字符、无控制字符；否则生成 UUID。
- 写入请求扩展与响应头。

### rate_limit_middleware

[rate_limit.rs](../../crates/server/src/rate_limit.rs)

| 分类 | 判定 | 每分钟/IP | 并发 | 超时 |
| --- | --- | ---: | ---: | ---: |
| 登录 | 路径为 `/api/auth/login` | 10 | 16 | 5s |
| 读 | GET | 600 | 128 | 10s |
| 写 | 其他方法 | 300 | 64 | 15s |

- 健康检查豁免。
- 计数失败（Redis 故障）→ 回退本地计数。
- 超限：`429 RATE_LIMITED` + `Retry-After: 1`。
- 并发满：`429`。
- 处理超时：`504 REQUEST_TIMEOUT`。

### auth_middleware

[auth.rs](../../crates/server/src/auth.rs)

1. 登录路径：放行，并在响应后写 `auth.login` 审计。
2. 健康检查：放行。
3. 读取 `Cookie` 中的 `jxc_session`；没有则 401。
4. SHA-256 后查会话，失败或过期 401。
5. 构造 `AuthContext { actor, session_id, user }` 放入请求扩展。
6. 建立 `tracing` span，串联 `request_id`、`tenant_id`、`user_id`、方法、路径。
7. 非 GET 请求在响应后 best-effort 写 `http.write` 审计，失败仅告警。

Cookie 工具：

- `session_cookie(token, max_age, secure)`
- `cleared_session_cookie(secure)`

## 6. Handler 组织

[handlers/mod.rs](../../crates/server/src/handlers/mod.rs)

- `IdempotencyKey`：`FromRequestParts` 提取器，要求 8–128 字符，否则 400。
- `ok(data)`：包装 `ApiResponse<T>`。
- `ok_page(page, limit, offset)`：包装分页响应。

| 文件 | 覆盖路由 |
| --- | --- |
| `handlers/auth.rs` | 登录、退出、当前用户、权限、改密 |
| `handlers/master_data.rs` | 商品、仓库、往来单位、分类、单位、别名、报价关系 |
| `handlers/orders.rs` | 采购单、销售单 |
| `handlers/inventory.rs` | 库存余额、流水、调整 |
| `handlers/foundation.rs` | 公司、部门、人员、单位组、字典、设置、食品扩展、选项 |
| `handlers/opening.rs` | 期初查询与初始化 |

Handler 只做：解析 DTO/参数 → 从 `AuthContext` 取 `ActorContext` → 调服务 → 包装响应。租户 ID 永远来自会话。

## 7. 错误映射

[error.rs](../../crates/server/src/error.rs)

| AppError / DomainError | HTTP | code |
| --- | --- | --- |
| `Domain::Validation` | 400 | `VALIDATION_ERROR` |
| 缺少幂等键 / JSON 解析失败 | 400 | 由提取器/框架返回 |
| `Unauthorized` | 401 | `UNAUTHORIZED` |
| `Forbidden` | 403 | `FORBIDDEN` |
| `Domain::NotFound` | 404 | `NOT_FOUND` |
| `Domain::InvalidState` | 409 | `INVALID_STATE` |
| `Domain::InsufficientStock` | 409 | `INSUFFICIENT_STOCK` |
| `Conflict` | 409 | `CONFLICT` |
| `Infrastructure` / `Domain::Infrastructure` | 500 | `INTERNAL_ERROR`（隐藏细节，仅日志记录） |
| 限流 | 429 | `RATE_LIMITED` |
| 请求超时 | 504 | `REQUEST_TIMEOUT` |
| 就绪失败 | 503 | `NOT_READY` |

## 8. 内嵌 Web

[web.rs](../../crates/server/src/web.rs) + [build.rs](../../crates/server/build.rs)

- `build.rs` 在 `embedded-web` feature 下读取 Dioxus 产物目录（默认 `target/dx/jxc-web/release/web/public`，可用 `JXC_WEB_DIST` 覆盖），生成 `EMBEDDED_ASSETS`。
- 若找不到 `index.html`，编译直接失败并提示先执行 `dx build`。
- 运行时 fallback：
  - `/api/*`、`/health/*` 未匹配 → 404。
  - 其他路径命中静态资源则返回；未命中回退 `index.html`（SPA 路由）。
  - `assets/*` 使用一年 immutable 缓存，其余 `no-cache`。
  - 按扩展名设置 `Content-Type`。

## 9. SQLite CLI

- [backup.rs](../../crates/server/src/backup.rs)：校验源库存在、目标不存在，使用 SQLite 在线备份机制生成副本。
- [importer.rs](../../crates/server/src/importer.rs)：见 [关键业务流程](06-关键业务流程.md#9-跨租户导入)。
