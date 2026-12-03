# 03 Crate 与模块职责

## 1. Workspace 成员

| Crate | 路径 | 职责 | 关键依赖 |
| --- | --- | --- | --- |
| `jxc-domain` | `crates/domain` | 聚合、实体、值对象、领域事件、仓储端口、SKU 领域服务 | 仅 async-trait / chrono / decimal / serde / uuid |
| `jxc-contracts` | `crates/contracts` | 前后端 DTO、`ApiResponse` / `Page` / `ApiError`、导入 Schema | `jxc-domain`、serde |
| `jxc-application` | `crates/application` | 用例编排、RBAC、写端口、策略端口、Outbox 分发 | domain、contracts |
| `jxc-infrastructure` | `crates/infrastructure` | PG/SQLite 仓储与写适配器、迁移、Argon2、Redis 限流、SKU 实现 | sqlx、argon2、redis（可选） |
| `jxc-server` | `crates/server` | Axum 入口、组合根、配置、中间件、Handler、CLI | axum、tokio、tower、sqlx |
| `jxc-web` | `crates/web` | Dioxus 页面、组件、API 客户端、样式 | dioxus、reqwest、contracts |
| `jxc-sample-industry` | `extensions/sample-industry` | 最小编译期行业扩展示例 | application、domain |

根 [Cargo.toml](../../Cargo.toml) 使用 `resolver = "3"`、`edition = "2024"`，并集中锁定依赖版本。

## 2. jxc-domain

入口：[lib.rs](../../crates/domain/src/lib.rs)

| 模块 | 文件 | 内容 |
| --- | --- | --- |
| `entities` | `entities/mod.rs` | 聚合与实体，见下表 |
| `value_objects` | `value_objects/` | `UnitSnapshot`、`StockQuantity`、`ProductAttributes`、`PartnerAttributes`、`WarehouseAttributes` |
| `events` | `events.rs` | `DomainEvent`、`EventLine` |
| `ids` | `ids.rs` | `typed_id!` 宏生成 24 个强类型 UUID |
| `repository` | `repository.rs` | 仓储 trait、`Pagination`、`Page<T>`、`CatalogQuery` |
| `services` | `services.rs` | `SkuGenerator` 领域服务、`SkuSequenceStatus`、`StubSkuGenerator` |
| `error` | `error.rs` | `DomainError` |

实体模块：

| 文件 | 主要类型 |
| --- | --- |
| `product.rs` | `Product` |
| `warehouse.rs` | `Warehouse` |
| `partner.rs` | `PartnerKind`、`PartnerRole`、`Partner` |
| `category.rs` | `CategoryKind`、`Category` |
| `product_unit.rs` | `ProductUnit` |
| `product_partner_link.rs` | `ProductPartnerLink` |
| `naming.rs` | `NameOwnerKind`、`AliasType`、`AliasSource`、`Alias` |
| `purchase_order.rs` | `PurchaseOrderStatus`、`PurchaseOrderLine`、`PurchaseOrder`、`ReceiptLine` |
| `sales_order.rs` | `SalesOrderStatus`、`SalesOrderLine`、`SalesOrder`、`ShipmentLine` |
| `stock.rs` | `MovementType`、`StockBalance`、`StockMovement` |
| `identity.rs` | `Role`、`User`、`Session`、`AuthenticatedUser` |
| `foundation.rs` | `CompanyProfile*`、`Department`、`Employee`、`UnitGroup`、`DictionaryEntry`、`SystemSetting` |
| `food.rs` | `FoodCapabilities`、`FoodProductProfile` |
| `opening.rs` | `OpeningBalanceKind`、`OpeningStockLine`、`OpeningBalanceLine`、`OpeningInitialization` |

## 3. jxc-contracts

入口：[lib.rs](../../crates/contracts/src/lib.rs)。按业务域拆分：

| 文件 | DTO |
| --- | --- |
| `auth.rs` | `LoginRequest`、`LoginResponse`、`CurrentUser`、`PermissionsDto`、`ChangePasswordRequest` |
| `master_data.rs` | 商品/仓库/往来单位/分类/单位/别名/报价关系的 Create/Update/Dto |
| `orders.rs` | `CreatePurchaseOrderRequest`、`PurchaseOrderDto`、`ReceivePurchaseRequest`、销售对称 DTO |
| `inventory.rs` | `StockBalanceDto`、`StockMovementDto`、`AdjustStockRequest` |
| `foundation.rs` | `CompanyDto`、`DepartmentDto`、`EmployeeDto`、`UnitGroupDto`、`DictionaryEntryDto`、`SystemSettingDto`、`FoundationOptionsDto` |
| `opening.rs` | 期初请求/DTO |
| `food.rs` | 食品扩展状态、能力、档案 DTO |
| `import.rs` | 跨租户导入 JSON Schema（`ImportFile` 及子结构） |

通用信封：

```rust
pub struct ApiResponse<T> { pub data: T }
pub struct Page<T> { pub items: Vec<T>, pub total: i64, pub limit: i64, pub offset: i64 }
pub struct ApiError { pub code: String, pub message: String }
```

## 4. jxc-application

入口：[lib.rs](../../crates/application/src/lib.rs)

| 文件 | 内容 |
| --- | --- |
| `auth.rs` | `ActorContext`、`AuthService`、`hash_token`、密码规则、角色校验 |
| `master_data.rs` | `MasterDataService`（商品/仓库/往来单位）、`CatalogService`（分类/单位/别名/报价关系） |
| `orders.rs` | `PurchaseService`、`SalesService`、`InventoryService`、DTO 转换 |
| `foundation.rs` | `FoundationService`（公司/部门/人员/单位组/字典/设置/食品扩展） |
| `opening.rs` | `OpeningService` |
| `port.rs` | 所有写端口、策略端口、仓储 bundle、校验默认实现 |
| `events.rs` | `DomainEventHandler`、`OutboxRepository`、`OutboxDispatcher` |
| `error.rs` | `AppError` |

## 5. jxc-infrastructure

入口：[lib.rs](../../crates/infrastructure/src/lib.rs)。按 feature 条件编译：

| 模块 | feature | 内容 |
| --- | --- | --- |
| `postgres.rs` | postgres | `PgDatabase`、`PgMigrator`、`PgAdminBootstrap` |
| `repositories/*` | postgres | PG 读仓储：master_data / catalog / orders / stock / auth / foundation / opening |
| `write.rs` | postgres | PG 写适配器：MasterData / PurchaseOrder / SalesOrder / Inventory / Catalog |
| `foundation_write.rs` | postgres | PG Foundation 写适配器 |
| `opening_write.rs` | postgres | PG 期初写适配器 |
| `outbox.rs` | postgres | PG Outbox 仓储 |
| `bundle.rs` | postgres | `PgRepositories` 聚合所有读仓储 |
| `sqlite/mod.rs` | sqlite | `SqliteDatabase`、`SqliteMigrator`、`SqliteAdminBootstrap` |
| `sqlite/repositories.rs` | sqlite | SQLite 读仓储 |
| `sqlite/write.rs` | sqlite | SQLite 写适配器 |
| `sqlite/catalog.rs` | sqlite | SQLite 目录/别名/报价关系读仓储 |
| `sqlite/foundation.rs` / `foundation_write.rs` | sqlite | 基础配置读写 |
| `sqlite/opening.rs` / `opening_write.rs` | sqlite | 期初读写 |
| `sqlite/outbox.rs` | sqlite | SQLite Outbox 仓储 |
| `sku.rs` | postgres / sqlite | `PgSkuGenerator`、`SqliteSkuGenerator` |
| `rate_limit.rs` | redis | `RedisRateLimitStore` |
| `password.rs` | 通用 | `Argon2PasswordHasher` |
| `mapping.rs` | 通用 | Decimal / UUID / 时间 / JSON 映射辅助 |
| `error.rs` | 通用 | `InfraError` 与 `AppError` / `DomainError` 转换 |

## 6. jxc-server

入口：[main.rs](../../crates/server/src/main.rs)

| 文件 | 职责 |
| --- | --- |
| `main.rs` | 解析 `backup` / `import` 子命令、初始化日志、加载配置、构建状态、启动 HTTP、优雅停机 |
| `config.rs` | `Config::from_env`、`Profile`、`WebMode`、`RateLimitMode`、启动校验 |
| `composition.rs` | 组合根：PG/SQLite 分支、迁移、管理员初始化、服务装配、后台任务 |
| `state.rs` | `AppState`：所有服务与共享依赖 |
| `routes.rs` | `/api` 路由表、CORS、中间件层 |
| `auth.rs` | 请求 ID、认证中间件、Cookie 生成/清除、健康检查 |
| `rate_limit.rs` | 分类限流、并发信号量、分类超时、本地限流存储 |
| `error.rs` | `ApiErrorResponse` 与 `AppError → HTTP` 映射 |
| `web.rs` | 内嵌静态资源与 SPA fallback |
| `backup.rs` | SQLite 在线备份 CLI |
| `importer.rs` | 跨租户 JSON 导入 CLI（业务键 upsert + FK 重映射） |
| `handlers/` | auth / master_data / orders / inventory / foundation / opening |

## 7. jxc-web

入口：[main.rs](../../crates/web/src/main.rs) → [App](../../crates/web/src/app.rs)

| 文件 | 职责 |
| --- | --- |
| `app.rs` | 根组件、登录态检查、登录页、页面枚举 |
| `layout.rs` | `AppShell` 侧边栏、导航分组、分类筛选、上下文菜单、安全设置、仪表盘、分页组件 |
| `master_data.rs` | 商品/仓库/往来单位列表与表单 |
| `catalog_ui.rs` | 分类编辑器、别名面板、商品/往来单位/仓库详情、图片字段、单位编辑、报价关系编辑 |
| `orders.rs` | 采购/销售订单列表、创建、详情、状态操作 |
| `inventory.rs` | 库存余额、流水、调整表单 |
| `opening_ui.rs` | 期初初始化 |
| `foundation_ui.rs` | 公司、部门、人员、单位组、字典 |
| `settings_ui.rs` | 系统参数面板 |
| `food_ui.rs` | 食品扩展页面 |
| `api.rs` | 全部 HTTP 调用封装 |
| `styles.css` | 全站样式（在 `app.rs` 中 `include_str!`） |

## 8. jxc-sample-industry

[extensions/sample-industry/src/lib.rs](../../extensions/sample-industry/src/lib.rs)：实现 `DomainEventHandler`，只处理 `sales.shipped`，记录租户、订单、明细数量与事件 ID，演示“不直接改库存表”的行业侧扩展方式。
