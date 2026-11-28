CREATE TABLE tenants (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TABLE users (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    username TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    display_name TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('admin', 'warehouse', 'sales', 'purchaser')),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (username)
);

CREATE TABLE sessions (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX idx_sessions_expires_at ON sessions(expires_at);

CREATE TABLE audit_logs (
    id TEXT PRIMARY KEY,
    tenant_id TEXT REFERENCES tenants(id),
    user_id TEXT REFERENCES users(id),
    action TEXT NOT NULL,
    object_type TEXT NOT NULL,
    object_id TEXT,
    detail TEXT NOT NULL DEFAULT '{}'
        CHECK (json_valid(detail) AND json_type(detail) = 'object' AND length(detail) <= 16384),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX idx_audit_logs_tenant_created ON audit_logs(tenant_id, created_at DESC);

CREATE TABLE products (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    sku TEXT NOT NULL,
    name TEXT NOT NULL,
    specification TEXT,
    unit TEXT NOT NULL,
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    metadata TEXT NOT NULL DEFAULT '{}'
        CHECK (json_valid(metadata) AND json_type(metadata) = 'object' AND length(metadata) <= 16384),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, sku)
);

CREATE INDEX idx_products_tenant_name ON products(tenant_id, name);

CREATE TABLE warehouses (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    code TEXT NOT NULL,
    name TEXT NOT NULL,
    address TEXT,
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, code)
);

CREATE INDEX idx_warehouses_tenant_name ON warehouses(tenant_id, name);

CREATE TABLE partners (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    kind TEXT NOT NULL CHECK (kind IN ('customer', 'supplier')),
    code TEXT NOT NULL,
    name TEXT NOT NULL,
    contact_name TEXT,
    phone TEXT,
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, kind, code)
);

CREATE INDEX idx_partners_tenant_kind_name ON partners(tenant_id, kind, name);

CREATE TABLE purchase_orders (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    order_no TEXT NOT NULL,
    supplier_id TEXT NOT NULL REFERENCES partners(id),
    warehouse_id TEXT NOT NULL REFERENCES warehouses(id),
    status TEXT NOT NULL CHECK (status IN ('draft', 'submitted', 'partially_received', 'completed', 'cancelled')),
    total_amount TEXT NOT NULL DEFAULT '0' CHECK (CAST(total_amount AS REAL) >= 0),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, order_no)
);

CREATE INDEX idx_purchase_orders_tenant_created ON purchase_orders(tenant_id, created_at DESC);
CREATE INDEX idx_purchase_orders_tenant_status ON purchase_orders(tenant_id, status);

CREATE TABLE purchase_order_lines (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    order_id TEXT NOT NULL REFERENCES purchase_orders(id) ON DELETE CASCADE,
    product_id TEXT NOT NULL REFERENCES products(id),
    quantity TEXT NOT NULL CHECK (CAST(quantity AS REAL) > 0),
    received_quantity TEXT NOT NULL DEFAULT '0'
        CHECK (CAST(received_quantity AS REAL) >= 0 AND CAST(received_quantity AS REAL) <= CAST(quantity AS REAL)),
    unit_price TEXT NOT NULL CHECK (CAST(unit_price AS REAL) >= 0)
);

CREATE INDEX idx_purchase_order_lines_order ON purchase_order_lines(tenant_id, order_id);

CREATE TABLE sales_orders (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    order_no TEXT NOT NULL,
    customer_id TEXT NOT NULL REFERENCES partners(id),
    warehouse_id TEXT NOT NULL REFERENCES warehouses(id),
    status TEXT NOT NULL CHECK (status IN ('draft', 'submitted', 'partially_shipped', 'completed', 'cancelled')),
    total_amount TEXT NOT NULL DEFAULT '0' CHECK (CAST(total_amount AS REAL) >= 0),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, order_no)
);

CREATE INDEX idx_sales_orders_tenant_created ON sales_orders(tenant_id, created_at DESC);
CREATE INDEX idx_sales_orders_tenant_status ON sales_orders(tenant_id, status);

CREATE TABLE sales_order_lines (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    order_id TEXT NOT NULL REFERENCES sales_orders(id) ON DELETE CASCADE,
    product_id TEXT NOT NULL REFERENCES products(id),
    quantity TEXT NOT NULL CHECK (CAST(quantity AS REAL) > 0),
    shipped_quantity TEXT NOT NULL DEFAULT '0'
        CHECK (CAST(shipped_quantity AS REAL) >= 0 AND CAST(shipped_quantity AS REAL) <= CAST(quantity AS REAL)),
    unit_price TEXT NOT NULL CHECK (CAST(unit_price AS REAL) >= 0)
);

CREATE INDEX idx_sales_order_lines_order ON sales_order_lines(tenant_id, order_id);

CREATE TABLE stock_balances (
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    warehouse_id TEXT NOT NULL REFERENCES warehouses(id),
    product_id TEXT NOT NULL REFERENCES products(id),
    quantity TEXT NOT NULL DEFAULT '0' CHECK (CAST(quantity AS REAL) >= 0),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    PRIMARY KEY (tenant_id, warehouse_id, product_id)
);

CREATE INDEX idx_stock_balances_product ON stock_balances(tenant_id, product_id);

CREATE TABLE stock_movements (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    warehouse_id TEXT NOT NULL REFERENCES warehouses(id),
    product_id TEXT NOT NULL REFERENCES products(id),
    movement_type TEXT NOT NULL CHECK (movement_type IN ('purchase_receipt', 'sales_shipment', 'adjustment_in', 'adjustment_out')),
    quantity TEXT NOT NULL CHECK (CAST(quantity AS REAL) > 0),
    balance_after TEXT NOT NULL CHECK (CAST(balance_after AS REAL) >= 0),
    reference_type TEXT NOT NULL,
    reference_id TEXT NOT NULL,
    note TEXT,
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX idx_stock_movements_tenant_created ON stock_movements(tenant_id, created_at DESC);
CREATE INDEX idx_stock_movements_product_created ON stock_movements(tenant_id, product_id, created_at DESC);
CREATE INDEX idx_stock_movements_warehouse_product ON stock_movements(tenant_id, warehouse_id, product_id, created_at DESC);

CREATE TABLE idempotency_records (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    idempotency_key TEXT NOT NULL,
    operation TEXT NOT NULL,
    reference_type TEXT NOT NULL,
    reference_id TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, idempotency_key)
);

CREATE INDEX idx_idempotency_reference ON idempotency_records(tenant_id, reference_type, reference_id);

CREATE TABLE outbox_events (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    event_name TEXT NOT NULL,
    payload TEXT NOT NULL CHECK (json_valid(payload)),
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'processed', 'failed')),
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    processed_at TEXT
);

CREATE INDEX idx_outbox_pending ON outbox_events(status, created_at)
    WHERE status IN ('pending', 'failed');

CREATE TRIGGER trg_stock_movements_no_update
BEFORE UPDATE ON stock_movements
BEGIN
    SELECT RAISE(ABORT, 'stock_movements is append-only');
END;

CREATE TRIGGER trg_stock_movements_no_delete
BEFORE DELETE ON stock_movements
BEGIN
    SELECT RAISE(ABORT, 'stock_movements is append-only');
END;
