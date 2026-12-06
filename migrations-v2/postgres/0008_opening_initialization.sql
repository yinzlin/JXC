CREATE TABLE opening_initializations (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    initialization_date DATE NOT NULL,
    note TEXT CHECK (note IS NULL OR length(note) <= 500),
    created_by UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id)
);

CREATE TABLE opening_stock_lines (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    initialization_id UUID NOT NULL REFERENCES opening_initializations(id) ON DELETE CASCADE,
    warehouse_id UUID NOT NULL REFERENCES warehouses(id),
    product_id UUID NOT NULL REFERENCES products(id),
    quantity NUMERIC(18, 4) NOT NULL CHECK (quantity > 0),
    unit_cost NUMERIC(18, 4) NOT NULL CHECK (unit_cost >= 0),
    total_cost NUMERIC(18, 4) NOT NULL CHECK (total_cost >= 0),
    note TEXT CHECK (note IS NULL OR length(note) <= 500),
    UNIQUE (tenant_id, initialization_id, warehouse_id, product_id)
);

CREATE INDEX idx_opening_stock_lines_product
    ON opening_stock_lines(tenant_id, product_id);

CREATE TABLE opening_balance_lines (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    initialization_id UUID NOT NULL REFERENCES opening_initializations(id) ON DELETE CASCADE,
    partner_id UUID NOT NULL REFERENCES partners(id),
    balance_kind TEXT NOT NULL CHECK (
        balance_kind IN ('receivable', 'payable', 'customer_advance', 'supplier_advance')
    ),
    amount NUMERIC(18, 4) NOT NULL CHECK (amount >= 0),
    note TEXT CHECK (note IS NULL OR length(note) <= 500),
    UNIQUE (tenant_id, initialization_id, balance_kind, partner_id)
);

CREATE INDEX idx_opening_balance_lines_partner
    ON opening_balance_lines(tenant_id, partner_id, balance_kind);
