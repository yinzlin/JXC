-- no-transaction
PRAGMA foreign_keys = OFF;
BEGIN IMMEDIATE;

-- Short-receipt closure keeps ordered/received quantities intact. SQLite
-- cannot replace the original unnamed status CHECK, so rebuild the header.
-- Foreign keys must stay off because purchase_order_lines has ON DELETE
-- CASCADE; dropping the parent would otherwise erase every order line.
CREATE TABLE purchase_orders_new (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    order_no TEXT NOT NULL,
    supplier_id TEXT NOT NULL REFERENCES partners(id),
    warehouse_id TEXT NOT NULL REFERENCES warehouses(id),
    status TEXT NOT NULL CHECK (status IN ('draft', 'submitted', 'partially_received', 'completed', 'cancelled', 'closed_short')),
    total_amount TEXT NOT NULL DEFAULT '0' CHECK (CAST(total_amount AS REAL) >= 0),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    close_reason TEXT,
    closed_at TEXT,
    closed_by TEXT REFERENCES users(id),
    UNIQUE (tenant_id, order_no)
);

INSERT INTO purchase_orders_new
    (id,tenant_id,order_no,supplier_id,warehouse_id,status,total_amount,
     created_at,updated_at,close_reason,closed_at,closed_by)
SELECT id,tenant_id,order_no,supplier_id,warehouse_id,status,total_amount,
       created_at,updated_at,NULL,NULL,NULL
FROM purchase_orders;

DROP TABLE purchase_orders;
ALTER TABLE purchase_orders_new RENAME TO purchase_orders;

CREATE INDEX idx_purchase_orders_tenant_created ON purchase_orders(tenant_id, created_at DESC);
CREATE INDEX idx_purchase_orders_tenant_status ON purchase_orders(tenant_id, status);

COMMIT;
PRAGMA foreign_keys = ON;
