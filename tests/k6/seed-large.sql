-- k6 大数据量种子（PostgreSQL 19 / 专用 _test 库专用）。
-- 目标：至少 1 万商品、10 万库存流水、100 租户（NFR-2 性能基线约定数据量）。
-- 用法：psql "$JXC_PERF_DATABASE_URL" -v ON_ERROR_STOP=1 -f tests/k6/seed-large.sql
-- 注意：
--  1) 只面向名称含 _test 的专用库；不得指向生产。
--  2) 以 TRUNCATE 重置本脚本管理的表，保留 tenants/users/sessions/system_settings 等引导数据。
--  3) UUID 用 gen_random_uuid()，数量/金额用确定性数值，便于复跑核对行数。
--  4) v2 读接口 /api/v2/stocks 读 stocks；流水读 stock_flows。legacy adjustments 写
--     stock_balances/stock_movements，本种子只填充 v2 读路径所需数据。
--  5) products.base_unit_id 与 product_units 存在可延迟的互相外键：为每个商品先生成
--     base_unit_id，再插入对应 is_base=true 的 product_units 行，COMMIT 时统一校验。

\set ON_ERROR_STOP on

BEGIN;

-- 仅重置由本种子写入的表；tenants/users 由服务 bootstrap 生成，保留。
TRUNCATE TABLE
  stock_cost_flows, stock_flows, stocks,
  product_sku_bindings, skus, goods, product_units, products,
  warehouses, units, tenant_sku_seq
  RESTART IDENTITY CASCADE;

-- 100 租户：第 1 个复用 bootstrap 租户（admin 所在），其余新建到 100。
INSERT INTO tenants (id, name)
SELECT gen_random_uuid(), format('perf-tenant-%s', i)
FROM generate_series(2, 100) AS g(i);

-- 每租户 1 个基准单位 + 1 个仓库。
INSERT INTO units (id, tenant_id, code, name, active, created_at, updated_at)
SELECT gen_random_uuid(), t.id, 'EA', '件', true, now(), now() FROM tenants t;

INSERT INTO warehouses (id, tenant_id, code, name, warehouse_type, counts_for_availability,
                        active, created_at, updated_at)
SELECT gen_random_uuid(), t.id, 'PERF-WH', '性能基线仓', 'normal', true, true, now(), now()
FROM tenants t;

-- staging：100 租户 × 100 商品 = 1 万行，编号 1..10000；先定好每个商品的 base_unit_id。
CREATE TEMP TABLE perf_seed_products ON COMMIT DROP AS
SELECT row_number() OVER (ORDER BY t.id, g.i) AS rn,
       t.id AS tenant_id, u.id AS unit_id, w.id AS warehouse_id,
       gen_random_uuid() AS product_id,
       gen_random_uuid() AS base_unit_id,
       format('PERF-G-%s', row_number() OVER (ORDER BY t.id, g.i)) AS code
FROM tenants t
JOIN units u ON u.tenant_id = t.id
JOIN warehouses w ON w.tenant_id = t.id
CROSS JOIN generate_series(1, 100) AS g(i);

INSERT INTO goods (id, tenant_id, goods_code, name, base_unit_id, track_inventory,
                   purchase_allowed, sales_allowed, active, created_at, updated_at)
SELECT gen_random_uuid(), tenant_id, code, format('性能商品 %s', rn), unit_id,
       true, true, true, true, now(), now()
FROM perf_seed_products;

INSERT INTO products (id, tenant_id, sku, name, specification, unit, active, created_at,
                      updated_at, base_unit_id, purchase_allowed, sales_allowed,
                      track_inventory, allow_negative_stock, tax_rate)
SELECT product_id, tenant_id, code, format('性能商品 %s', rn), NULL, '件', true, now(), now(),
       base_unit_id, true, true, true, false, 0
FROM perf_seed_products;

-- 每个商品一个基准计量单位，id = products.base_unit_id（满足互相延迟外键）。
INSERT INTO product_units (id, tenant_id, product_id, name, factor_to_base, is_base, active,
                           created_at, updated_at)
SELECT base_unit_id, tenant_id, product_id, '件', 1, true, true, now(), now()
FROM perf_seed_products;

INSERT INTO skus (id, tenant_id, goods_id, sku_code, unit_id, conversion_rate,
                  is_enabled, created_at, updated_at)
SELECT gen_random_uuid(), g.tenant_id, g.id, g.goods_code, g.base_unit_id, 1, true, now(), now()
FROM goods g;

INSERT INTO product_sku_bindings (tenant_id, product_id, sku_id, created_at)
SELECT sp.tenant_id, sp.product_id, s.id, now()
FROM perf_seed_products sp
JOIN skus s ON s.tenant_id = sp.tenant_id AND s.sku_code = sp.code;

-- 每租户 SKU 序号推进到上限，避免后续创建冲突。
INSERT INTO tenant_sku_seq (tenant_id, next_no, updated_at)
SELECT id, 99999999, now() FROM tenants
ON CONFLICT (tenant_id) DO UPDATE SET next_no = EXCLUDED.next_no, updated_at = now();

-- 每租户首个 SKU + 仓库，一条聚合库存余额。
CREATE TEMP TABLE perf_seed_stock ON COMMIT DROP AS
SELECT t.id AS tenant_id, w.id AS warehouse_id,
       (SELECT s.id FROM skus s WHERE s.tenant_id = t.id ORDER BY s.sku_code LIMIT 1) AS sku_id
FROM tenants t
JOIN warehouses w ON w.tenant_id = t.id;

INSERT INTO stocks (id, tenant_id, warehouse_id, sku_id, batch_no, qty, reserved_qty,
                    avg_cost, total_amount, version, created_at, updated_at)
SELECT gen_random_uuid(), tenant_id, warehouse_id, sku_id, '', 1000, 0, 1.000000, 1000,
       0, now(), now()
FROM perf_seed_stock;

-- 10 万库存流水：每租户 1000 条（100 × 1000）。
INSERT INTO stock_flows (id, tenant_id, warehouse_id, sku_id, batch_no, direction,
                         movement_type, qty, qty_after, input_qty, unit_name_snapshot,
                         unit_factor, reference_type, reference_id, source_line_key,
                         request_key, occurred_at, created_at, reversed)
SELECT gen_random_uuid(), ps.tenant_id, ps.warehouse_id, ps.sku_id, '', 'in',
       'adjustment_in', 1, g.n, 1, '件', 1,
       'seed', format('seed-%s-%s', ps.tenant_id, g.n), format('line-%s', g.n),
       format('seed-req-%s-%s', ps.tenant_id, g.n),
       now() - (g.n || ' seconds')::interval, now(), false
FROM perf_seed_stock ps
CROSS JOIN generate_series(1, 1000) AS g(n);

COMMIT;

-- 行数核对输出。
SELECT 'tenants' AS table_name, count(*) FROM tenants
UNION ALL SELECT 'units', count(*) FROM units
UNION ALL SELECT 'warehouses', count(*) FROM warehouses
UNION ALL SELECT 'goods', count(*) FROM goods
UNION ALL SELECT 'skus', count(*) FROM skus
UNION ALL SELECT 'products', count(*) FROM products
UNION ALL SELECT 'product_units', count(*) FROM product_units
UNION ALL SELECT 'product_sku_bindings', count(*) FROM product_sku_bindings
UNION ALL SELECT 'stocks', count(*) FROM stocks
UNION ALL SELECT 'stock_flows', count(*) FROM stock_flows
ORDER BY table_name;
