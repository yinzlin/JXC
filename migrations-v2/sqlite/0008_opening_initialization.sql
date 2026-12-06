CREATE TABLE opening_initializations (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    initialization_date TEXT NOT NULL,
    note TEXT CHECK (note IS NULL OR length(note) <= 500),
    created_by TEXT NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id)
);

CREATE TABLE opening_stock_lines (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    initialization_id TEXT NOT NULL REFERENCES opening_initializations(id) ON DELETE CASCADE,
    warehouse_id TEXT NOT NULL REFERENCES warehouses(id),
    product_id TEXT NOT NULL REFERENCES products(id),
    quantity TEXT NOT NULL CHECK (CAST(quantity AS REAL) > 0),
    unit_cost TEXT NOT NULL CHECK (CAST(unit_cost AS REAL) >= 0),
    total_cost TEXT NOT NULL CHECK (CAST(total_cost AS REAL) >= 0),
    note TEXT CHECK (note IS NULL OR length(note) <= 500),
    UNIQUE (tenant_id, initialization_id, warehouse_id, product_id)
);

CREATE INDEX idx_opening_stock_lines_product
    ON opening_stock_lines(tenant_id, product_id);

CREATE TABLE opening_balance_lines (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    initialization_id TEXT NOT NULL REFERENCES opening_initializations(id) ON DELETE CASCADE,
    partner_id TEXT NOT NULL REFERENCES partners(id),
    balance_kind TEXT NOT NULL CHECK (
        balance_kind IN ('receivable', 'payable', 'customer_advance', 'supplier_advance')
    ),
    amount TEXT NOT NULL CHECK (CAST(amount AS REAL) >= 0),
    note TEXT CHECK (note IS NULL OR length(note) <= 500),
    UNIQUE (tenant_id, initialization_id, balance_kind, partner_id)
);

CREATE INDEX idx_opening_balance_lines_partner
    ON opening_balance_lines(tenant_id, partner_id, balance_kind);
