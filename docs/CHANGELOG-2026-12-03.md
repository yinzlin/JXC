# 变更说明（2026-12-03）

## 概述

本轮工作围绕「让 server（PostgreSQL）形态的价格策略链路真正可用」展开，并在验证过程中发现并修复了 4 个存量 bug（其中 2 个在 PG 迁移、1 个在启动引导、1 个在幂等契约）。同时补齐了 Code Wiki 与源码的差距清单，并清理了本地验证数据。

涉及两种发布形态：

- **server**：PostgreSQL + Redis，多实例事实来源。
- **windows-single**：SQLite + 内嵌 Web，单 exe。

---

## 一、功能补全：PostgreSQL 价格策略链路

价格策略模块此前只有 SQLite 侧完整实现，PG 侧是占位桩，server 形态调用会返回「暂未实现」。本轮补齐全链路。

| 文件 | 变更 |
|---|---|
| `migrations/0023_price_strategies.sql`（新增） | PG 版价格策略表，与 SQLite 0023 对齐：`UUID` / `NUMERIC(18,4)` / `TIMESTAMPTZ`，`CHECK(kind)`、`CHECK(price>0)`、3 个租户维度索引。 |
| `crates/infrastructure/src/price_strategy_pg.rs`（新增） | `PgPriceStrategyRepository`（读，动态条件分页）与 `PgPriceStrategyWriter`（写，create/update/delete 全走 `reserve_idempotency` 单事务幂等）。 |
| `crates/infrastructure/src/price_strategy_pg_stub.rs`（删除） | 原占位桩所有方法返回「暂未实现」，已移除。 |
| `crates/infrastructure/src/lib.rs` | 改模块声明、导出两个新类型。 |
| `crates/server/src/composition.rs` | PG 组合根从占位桩切换为 pool-backed 真实实现。 |

---

## 二、Bug 修复

### 1. PG 形态启动阻断：`jsonb` 绑定类型错误

- **文件**：`crates/infrastructure/src/postgres.rs`
- **现象**：server 启动引导默认系统设置时报错 `42804`，服务无法启动。
- **根因**：把 `serde_json::Value` 先 `to_string` 成文本再绑定到 `jsonb` 列，PG 拒绝隐式转换。
- **修复**：改为绑定 `sqlx::types::Json(&value)`。

### 2. 价格策略幂等失效：重放返回不同实体

- **文件**：`crates/application/src/port.rs`、`crates/application/src/price_strategy.rs`、`crates/infrastructure/src/price_strategy_pg.rs`、`crates/infrastructure/src/sqlite/write.rs`
- **现象**：同一 `Idempotency-Key` 重放时生成了新记录、返回不同 ID。
- **根因**：`PriceStrategyWritePort` 的 create/update 原来返回 `()`，重放时应用层拿着新构造、未落库的实体生成 DTO，与项目其他写端口「返回持久化实体」的惯例不一致。
- **修复**：契约改为返回持久化实体；PG 与 SQLite 两侧在重放分支按 `idempotency_records.reference_id` 回读原记录。
- **回归测试**：`crates/infrastructure/tests/price_strategy_idempotency.rs`（新增），默认可运行。

### 3. 0017 超长约束名截断，DROP 静默跳过

- **文件**：`migrations/0005_partner_roles_and_links.sql`、`migrations/0017_partner_link_aliases.sql`、`migrations/0024_drop_legacy_partner_link_unique.sql`（新增）、`migrations-sqlite/0024_drop_legacy_partner_link_unique.sql`（新增）
- **根因**：0005 的 `UNIQUE (tenant_id, product_id, partner_id, partner_role)` 未显式命名，PG 自动生成名 70 字节，被截断为 `..._partn_key`；0017 按完整名 DROP，又被按另一规则截成 `..._partner_r`，两者永不相等，`IF EXISTS` 静默跳过。旧约束残留，阻止同一商品/往来单位/角色保存多条别名（违反 0017 设计意图）。
- **修复（源头 + 兜底双层）**：
  - 源头：0005 给约束显式命名 `uq_product_partner_links_identity`，0017 按显式名精确删除 —— 新库不再产生截断告警，0017 执行即清除旧约束。
  - 兜底：0024 用 `pg_constraint` 按列集合动态定位并删除残留旧约束，兼容「已按旧版初始化、尚未重建」的存量库；对新库为空操作。SQLite 0024 仅用于版本对齐（SQLite 0017 重建表已正确移除约束）。
- **业务语义验证**：不同别名可共存（0017 意图），完全相同的别名被 `uq_product_partner_links_alias` 拒绝。

### 4. 0011 别名迁移：回填前未删名称唯一约束

- **文件**：`migrations/0011_ordered_aliases.sql`
- **现象**：PG ignored 用例中，历史重命名「改回原名」产生重名历史记录，回填别名时撞旧名称唯一约束，迁移失败。
- **根因**：0011 先回填历史别名、之后才 `DROP CONSTRAINT ...name_key`，顺序颠倒。
- **修复**：把三张表（product/partner/warehouse_aliases）的 `DROP CONSTRAINT ...name_key` 前移到回填之前；回填后由 partial unique index 仅约束手工别名。SQLite 0011 用重建表、新表无名称唯一约束，不受影响，无需改动。
- **验证用例**：`postgres_ordered_alias_migration_preserves_history_and_drops_legacy_tables`。

---

## 三、测试修正与新增

| 文件 | 变更 |
|---|---|
| `crates/infrastructure/tests/postgres.rs` | 修正 3 个 ignored 用例的过时 INSERT：补 `stock_movements.input_quantity`、`product_units.factor_to_base`（0006 引入的必填列）；历史 `changed_at` 从字符串改为 `DateTime<Utc>` 绑定。 |
| `crates/infrastructure/tests/price_strategy_idempotency.rs`（新增） | 价格策略 create/update 幂等重放回归测试。 |

---

## 四、文档

| 文件 | 变更 |
|---|---|
| `docs/code-wiki/14-文档差距清单.md`（新增） | 逐篇列出 Code Wiki（01–13）与源码的差距：三模块（商品条码、电子秤/PLU、价格策略）完全未覆盖；强类型 ID 24→28；Page 枚举缺 `PriceStrategies`；迁移表只到 0018（实际到 0024）；路由/Handler/服务/端口表缺项；含本轮验证与修复记录。 |
| `docs/code-wiki/README.md` | 导航加入第 14 篇链接。 |

---

## 五、破坏性提示：迁移 checksum 变化

本轮修改了 3 个**已发布迁移**的内容：

- `migrations/0005_partner_roles_and_links.sql`
- `migrations/0011_ordered_aliases.sql`
- `migrations/0017_partner_link_aliases.sql`

**任何已执行过旧版这些迁移的库，再次启动时会出现 checksum 不匹配。** 处理方式二选一：

1. **重建库**（推荐用于开发/测试环境）：drop + create 后重新跑迁移。
2. **同步 checksum**：确认数据无损后，用 `sqlx migrate` 相关手段更新 `_sqlx_migrations.checksum`（生产环境谨慎评估）。

本地 `jxc`、`jxc_infra_test` 库已重建，不受影响。

---

## 六、验证记录

| 项目 | 结果 |
|---|---|
| 24 个 PG 迁移全新库按序应用 | 通过，无截断告警 |
| `price_strategies` 表结构 | 3 索引 / 2 CHECK / 3 外键，正确 |
| 0017 源头修复 | 无截断告警，旧约束清除，新唯一索引就位 |
| 0017 业务语义 | 不同别名共存 OK；重复别名被 `uq_product_partner_links_alias` 拒绝 |
| 0024 新库空操作 | 匹配 0 条旧约束，安全空转 |
| PG ignored 用例串行 | 3/3 通过（含 0011 迁移验证） |
| 价格策略幂等回归 | 1/1 通过 |
| `cargo check -p jxc-server` | 通过 |
| `cargo check -p jxc-infrastructure --features sqlite` | 通过 |
| 端到端 API（本地 3100） | 登录 → 建商品 → 价格策略 create/update/delete/list → 同键重放返回同一实体，全部通过 |

> PG 集成测试必须加 `--test-threads=1`：3 个用例各自 `DROP SCHEMA public`，并行会互相破坏。

---

## 七、本地环境与遗留

- 本地 `.env`（已被 `.gitignore` 忽略）配置 PG 连接与 3100 端口；凭据仅本地生效，生产由部署环境注入。
- 本机 5432 的 `jxc`、`jxc_infra_test` 已重建为干净状态（业务表 0 行 / 0 张表）。
- 遗留（非本轮引入）：`windows-single` 编译需先 `dx build --platform web --release` 或设置 `JXC_WEB_DIST` 生成内嵌 Web 产物。
