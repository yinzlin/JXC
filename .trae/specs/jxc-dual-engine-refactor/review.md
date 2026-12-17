# JXC 双引擎重构 - Independent Review

本文件当前只记录 Task 10 收口范围的独立检查点，不代表整个规格的所有任务已完成。

- [x] CP-R10.1: 反审核状态、数量与幂等恢复
  - **Type**: `rule`
  - **Covers**: AC-7、TR-10.2
  - **Evidence**:
    - I-4 修复：`executed_detail_ids` + `restore_details` 仅处理实际执行明细；Check/CostAdjust 跳过数量核对；`flows.is_empty() && executed_details.is_empty()` 双空才拒绝。
    - SQLite 定向 8/8（含 `partial_multi_line_and_zero_difference_count_can_be_reversed`）；PG 定向 1/1。
    - R3 independent static review **pass**。

- [x] CP-R10.2: 期间与后续消耗拦截在并发下仍有效
  - **Type**: `rule`
  - **Covers**: FR-5、AC-10、TR-10.2、TR-10.3
  - **Evidence**:
    - I-1 谓词：`ensure_no_later_consumption` → `later.direction='out' OR later.direction='adjust'`（SQLite rowid、PG posting_seq 稳定顺序；bill_id NOT IS/DISTINCT 排除本单）。
    - I-2 并发：PG `lock_period_for_check`（共享 advisory lock）+ 所有单据执行入口统一调用；close/reopen 拿排他 lock 互斥。SQLite `BEGIN IMMEDIATE` 写事务天然串行。
    - I-5 PG stocks 锁前移：`lock_flow_stocks_pre_flows`（仅 bill.details 推键，BTreeSet 稳定顺序 FOR UPDATE）在所有 SELECT 之前，READ COMMITTED 下 wait 后重读 flows 一定看到 post-commit 快照。
    - I-5 数据库层双保险：0048 双端迁移 `CREATE UNIQUE INDEX stock_bill_executions(tenant_id,bill_id,reversal_key) WHERE reversal_key IS NOT NULL`。
    - R3 independent static review **pass**。

- [x] CP-R10.3: 原流水、精确成本、权限与审计可追溯
  - **Type**: `rule`
  - **Covers**: AC-7、AC-10、AC-14、TR-10.1、TR-10.2
  - **Evidence**:
    - I-3 历史成本分步精确解析：stock_flow_id → 执行行 cost_flow_id → 执行行 cost_amount → 同单据/明细/方向唯一候选；任何歧义显式 conflict，不静默零成本。
    - 0047 双端迁移：执行行加 `reversed/reversal_key` 与索引、成本流水加 `stock_flow_id`、PG 另增 `posting_seq identity` 与 stage CHECK 含 `'reverse'`。
    - 双端汇总过滤 6 处加 `reversed=0/FALSE AND reversal_key IS NULL`；对账净额故意含反向流水。
    - 权限：`actor.role != Role::Admin` 403；`Idempotency-Key` 必填；`legacy_order_id` 禁止。
    - 审计 `stock_bill.reverse_execute` 与库存更新同事务。
    - R3 independent static review **pass**。

## Review History

### Review R3 — **pass** ✅

- **Result**: `pass`
- **Reviewer**: fresh independent（纯静态代码审计，未运行测试）
- **Scope**: 验证 I-1~I-5 全部修复 + 整体完整性。
- **Checks Performed**: reverse_pg/sqlite 全函数、accounting_period_pg、stock_bill_pg/sqlite 入口/过滤六处、ledger 双端、stock_reconciliation 双端、costing、0047/0048 双端迁移、schema_generation L91、routes.rs、handler、service 应用层权限。
- **Checkpoint Results**:
  - CP-R10.1: `pass`
  - CP-R10.2: `pass`
  - CP-R10.3: `pass`
- **Findings**: **未发现可证实 actionable finding（P0/P1/P2 均无）**。R3 仅提两个 advisory：
  - 清理 `stock_bill_pg.rs` L2267 / `stock_bill_sqlite.rs` L1892 的 dead_code 旧版 `reverse_execute_stock_bill`（有幂等/锁缺陷，但当前无人调用）——已列入 Completion Evidence "已知技术债"。
  - 如有 PG 可用实例，手动跑 `schema_generation.rs::concurrent_postgres_migrations_and_generation_checks_agree_on_v2_database` 验证版本 48 实际落地。
- **AC/TR 独立判断**: AC-7 ✅ / AC-10 ✅ / AC-14 ✅ / TR-10.1 ✅ / TR-10.2 ✅ / TR-10.3 ✅ 全部满足。

### Review R2 — fail（新增 PG 并发锁窗口 P1 缺陷）

- **Result**: `fail`
- **Checkpoint Results**: CP-R10.1/10.2/10.3 静态 pass，但发现新 P1 I-5。
- **I-5 / P1 actionable (已修复)**：PG READ COMMITTED 下 stocks FOR UPDATE 在 load_flows 之后 → T2 带陈旧 flows 继续，可能插入脏 reversal marker。修复：`lock_flow_stocks_pre_flows` 前移到所有 SELECT 之前；0048 唯一索引作为双保险。

### Review R1 — fail（4 项 P1）

- **Result**: `fail`
- **I-1 / P1 actionable (已修复)**：谓词 `later.direction='out' OR ?6='adjust'` 误把原方向当条件 → 改 `later.direction='out' OR later.direction='adjust'`。
- **I-2 / P1 actionable (已修复)**：PG 期间检查与 close/reopen 无共同锁 → 新增共享 advisory lock + 所有入口统一调用。
- **I-3 / P1 actionable (已修复)**：LEFT JOIN 未匹配成本流水时 NULL→0 回冲 → 分步精确解析，歧义显式 conflict。
- **I-4 / P1 actionable (已修复)**：每个明细按整单数量恢复 → 只恢复实际执行明细，Check/CostAdjust 跳过数量核对。

### 最终定向验证（2026-12-17）:
  - SQLite 反审核：**8/8**
  - PG 反审核定向：**1/1**
  - SQLite 对账：**1/1**、PG 对账 ignored：**1/1**
  - SQLite `stock_bill_v2`：**3/3**
  - PostgreSQL `--ignored --test-threads=1`：退出码 0（postgres 16/16、stock_bill_pg_v2 5/5、ledger/reservation/opening/reconciliation/schema 均通过）
  - HTTP `stock_bill_http_sqlite`：**21/21**
  - `cargo test --workspace --all-features`：退出码 0
  - `cargo clippy --workspace --all-targets --all-features -- -D warnings`：退出码 0
  - `cargo fmt --all -- --check`：退出码 0
  - schema 版本断言：**48**

## Completion Evidence

详见 [tasks.md Task 10 Completion Evidence](file:///E:/JXC/.trae/specs/jxc-dual-engine-refactor/tasks.md)。
