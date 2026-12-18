# k6 大数据量性能基线执行报告（2026-12-18）

> 本文记录 `docs/operations.md` 第 6 节约定的 NFR-2 性能基线在本机 PostgreSQL 19 上的**实际运行证据**。此前报告标注的"k6 缺口、无种子"已由本次执行补齐。数据全部来自专用测试库 `jxc_perf_test`（名称含 `_test`），未触碰生产库 `jxc`。

## 1. 环境

| 项 | 实际值 |
| --- | --- |
| OS | Windows（Git Bash），本机 |
| k6 | `k6.exe v2.4.0 (commit/dd9395906d, go1.26.11, windows/amd64)`，从 `https://dl.k6.io/msi/k6-latest-amd64.msi` 解出，置于 `.tools/k6/k6.exe`（未提交） |
| 数据库 | PostgreSQL 19.0（本机 `D:\Program Files\PostgreSQL\19`，端口 5432，用户 `jxc`） |
| 测试库 | `jxc_perf_test`（-owner jxc），迁移由 `target/release/jxc-server.exe`（默认 features 含 postgres）以 `RUN_MIGRATIONS=true` 执行 |
| 服务 | 同一 release 二进制，profile=server，`127.0.0.1:3200`，`DATABASE_MAX_CONNECTIONS=20`，`RATE_LIMIT_MODE=local`，admin/PerfTest!2026 |
| 约定对照 | 报告第 6 节原定 WSL2/2 副本 API；本次为本机单副本 Windows 直接运行，**硬件与拓扑不同**，数值供回归参考，不作跨环境等同结论 |

## 2. 种子与行数（可复现）

脚本：`tests/k6/seed-large.sql`（`psql -v ON_ERROR_STOP=1 -f`），约 17 秒完成，`ANALYZE` 后执行。

| 表 | 行数 | 说明 |
| --- | --- | --- |
| tenants | 100 | 第 1 个为 bootstrap 租户，其余 99 新建 |
| units / warehouses | 100 / 100 | 每租户 1 基准单位、1 仓 |
| goods / skus / products / product_sku_bindings | 10,000 / 10,000 / 10,000 / 10,000 | 每租户 100 商品，一一绑定 |
| product_units | 10,000 | 每商品 1 基准单位，满足可延迟双向外键 |
| stocks | 100 | 每租户 1 条聚合余额（v2 读路径） |
| stock_flows | 100,000 | 每租户 1,000 条流水（v2 流水读路径） |

达标核对：1 万商品 ✅、10 万流水 ✅、100 租户 ✅（达到第 6 节"至少"门槛）。种子刚完成时 products=10,000；`k6-seed-count.txt` 在全部四个脚本跑完后采集，显示 products=10,003（read/write/smoke 的 `setup()` 各建了 1 个测试商品），仍满足门槛。原始计数输出见 `target/acceptance/k6-seed-count.txt`。

## 3. EXPLAIN 证据

| 查询 | 计划 | 结果 |
| --- | --- | --- |
| `stocks WHERE tenant_id=… ORDER BY warehouse_id,sku_id LIMIT 50` | Seq Scan（表仅 100 行）/ quicksort | 0.324ms，shared hit=5；小表顺序扫描合理 |
| `stock_flows WHERE tenant_id=… AND sku_id=… ORDER BY occurred_at DESC,id DESC LIMIT 50` | **Bitmap Index Scan on idx_stock_flows_sku_time** + top-N heapsort，无落盘 | 命中 1,000 行，8.197ms，shared hit=1025，索引生效 |
| `products WHERE tenant_id=… ORDER BY name LIMIT 20` | **Index Scan using idx_products_tenant_name** | 0.061ms，shared hit=5，索引生效 |

原始输出：`target/acceptance/k6-explain-stocks.txt`、`k6-explain-flows.txt`、`k6-explain-products.txt`。未见高成本全表扫描或排序落盘。

## 4. k6 执行结果（全部退出码 0）

阈值：读 P95 < 300ms，写 P95 < 500ms，HTTP 失败率 < 0.1%。k6 阈值未达标会以非零码退出，四次运行均退出 0，即阈值全部通过。

| 脚本 | 负载 | 读 P95 | 写 P95 | 总 P95 | 失败率 | 结论 |
| --- | --- | --- | --- | --- | --- | --- |
| `smoke.js` | 1 VU × 3 迭代 | — | — | 69.11ms | 0/15 (0%) | 9 项 check 全绿 |
| `read.js` | 5 req/s × 30s，5 VU | **12.99ms** | — | 14.29ms | 0/306 (0%) | 通过 |
| `write.js` | 2 req/s × 30s，5 VU | — | **23.52ms** | 25ms | 0/64 (0%) | 通过 |
| `baseline.js` | 读 5/s(20 VU) + 写 2/s(5 VU) × 2min | **26.87ms** | **35.41ms** | 30.51ms | 0/846 (0%) | 通过，1447/1447 check |

日志与摘要：`target/acceptance/k6-{smoke,read,write,baseline}.log` 与 `k6-*-summary.json`。

说明：`read.js` / `write.js` 的 `vus_max=5` 但并发峰值显示 1，是 `constant-arrival-rate` 在 5 req/s、每次迭代含 `sleep(0.2/0.5)` 下实际只需 1 个 VU 即可满足到达率，属正常调度，不是负载不足。

## 5. 结论与边界

- 本次在**真实 1 万商品 / 10 万流水 / 100 租户**数据上跑通了 `operations.md` 第 6 节的性能门槛，读 26.87ms、写 35.41ms，远低于 300/500ms；补齐了此前报告的 k6 与种子缺口。
- 环境为**本机 Windows 单副本**，与第 6 节约定的 WSL2/API 2 副本拓扑不同；本报告作为该拓扑下的实测证据登记，不宣称等价于约定环境的认证结果。
- `tests/k6/common.js` 中对象键不能用模板字面量（k6 goja 引擎报 `Unexpected token`），已改为静态键 `'setup write succeeds'`；三个脚本现已可正常加载运行。
- k6 二进制置于 `.tools/k6/k6.exe`（本机工具，未提交仓库）；仓库内脚本可移植到任何安装 k6 ≥ 2.4 的机器复跑。

## 5.1 复跑记录（2026-12-18 晚）

应用启动后再次串行实跑四个脚本（同一库、同一服务，种子已在库中未重灌），退出码均为 0，证据存为 `target/acceptance/k6-*-rerun.log` 与 `k6-*-rerun-summary.json`。

| 脚本 | 读 P95 | 写 P95 | 失败率 | check | 结论 |
| --- | --- | --- | --- | --- | --- |
| `smoke.js` | — | — | 0/15 | 9/9 | 通过 |
| `read.js` | 29.73ms | — | 0/306 | — | 通过 |
| `write.js` | — | 19.95ms | 0/64 | — | 通过 |
| `baseline.js`（2min） | 9.1ms | 16.99ms | 0/846 | 1447/1447 | 通过 |

复跑后计数：products/skus=10,006（较种子 10,000 多 6，为 smoke/read/write/baseline 的 `setup()` 各建测试商品所致）、stock_flows=100,000、tenants=100，见 `target/acceptance/k6-seed-count-rerun.txt`。门槛仍全部达标；数值波动属正常调度差异。

## 6. 复现命令

```bash
# 1) 建库与迁移（超用户建库；owner 为 jxc）
psql -U postgres -c "CREATE DATABASE jxc_perf_test OWNER jxc;"
export DATABASE_URL='postgres://jxc:<pwd>@127.0.0.1:5432/jxc_perf_test'
# 以 server + RUN_MIGRATIONS=true 启动一次完成迁移，再正常启动 bootstrap admin

# 2) 种子
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f tests/k6/seed-large.sql
psql "$DATABASE_URL" -c 'ANALYZE;'

# 3) k6
export BASE_URL=http://127.0.0.1:3200 USERNAME=admin PASSWORD='<bootstrap admin password>'
k6 run tests/k6/smoke.js
k6 run tests/k6/read.js
k6 run tests/k6/write.js
k6 run tests/k6/baseline.js --summary-export=target/k6-summary.json
```
