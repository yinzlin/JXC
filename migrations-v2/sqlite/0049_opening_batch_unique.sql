-- Opening stock lines are keyed per batch in v2. Rebuild the table so the
-- legacy (tenant, initialization, warehouse, product) unique key becomes
-- (tenant, initialization, warehouse, product, batch_no).

CREATE TABLE opening_stock_lines_new (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    initialization_id TEXT NOT NULL REFERENCES opening_initializations(id) ON DELETE CASCADE,
    warehouse_id TEXT NOT NULL REFERENCES warehouses(id),
    product_id TEXT NOT NULL REFERENCES products(id),
    quantity TEXT NOT NULL CHECK (CAST(quantity AS REAL) > 0),
    unit_cost TEXT NOT NULL CHECK (CAST(unit_cost AS REAL) >= 0),
    total_cost TEXT NOT NULL CHECK (CAST(total_cost AS REAL) >= 0),
    sku_id TEXT,
    batch_no TEXT NOT NULL DEFAULT '' CHECK (length(batch_no) <= 64),
    expire_date TEXT CHECK (expire_date IS NULL OR length(expire_date) = 10),
    sku_qty INTEGER NOT NULL DEFAULT 0,
    sku_unit_cost INTEGER NOT NULL DEFAULT 0,
    note TEXT CHECK (note IS NULL OR length(note) <= 500),
    UNIQUE (tenant_id, initialization_id, warehouse_id, product_id, batch_no)
);

INSERT INTO opening_stock_lines_new (
    id, tenant_id, initialization_id, warehouse_id, product_id,
    quantity, unit_cost, total_cost, sku_id, batch_no, expire_date,
    sku_qty, sku_unit_cost, note
)
SELECT
    id, tenant_id, initialization_id, warehouse_id, product_id,
    quantity, unit_cost, total_cost, sku_id, batch_no, expire_date,
    sku_qty, sku_unit_cost, note
FROM opening_stock_lines;

DROP TABLE opening_stock_lines;
ALTER TABLE opening_stock_lines_new RENAME TO opening_stock_lines;

CREATE INDEX idx_opening_stock_lines_product
    ON opening_stock_lines(tenant_id, product_id);
CREATE INDEX idx_opening_stock_lines_sku
    ON opening_stock_lines(tenant_id, sku_id);
