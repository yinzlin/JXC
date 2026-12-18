-- Task 14 price lists: deterministic price resolution and order snapshots.
-- Prices are six-decimal fixed-point integers; dates are ISO-8601 text.
CREATE TABLE price_list (
    id             TEXT PRIMARY KEY,
    tenant_id      TEXT NOT NULL REFERENCES tenants(id),
    code           TEXT NOT NULL CHECK (length(trim(code)) BETWEEN 1 AND 64),
    name           TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 128),
    kind           TEXT NOT NULL CHECK (kind IN ('purchase','sales')),
    partner_id     TEXT REFERENCES partners(id),
    partner_role   TEXT CHECK (partner_role IS NULL OR partner_role IN ('supplier','customer')),
    channel        TEXT CHECK (channel IS NULL OR length(trim(channel)) BETWEEN 1 AND 64),
    priority       INTEGER NOT NULL DEFAULT 0 CHECK (priority BETWEEN -100000 AND 100000),
    effective_from TEXT NOT NULL,
    effective_to   TEXT,
    active         INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    remark         TEXT CHECK (remark IS NULL OR length(remark) <= 1000),
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL,
    CONSTRAINT uq_price_list_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_price_list_code UNIQUE (tenant_id, code),
    CONSTRAINT ck_price_list_period CHECK (effective_to IS NULL OR effective_to >= effective_from),
    FOREIGN KEY (tenant_id, partner_id) REFERENCES partners(tenant_id, id)
);

CREATE INDEX idx_price_list_resolution
    ON price_list(tenant_id, kind, active, effective_from, effective_to);

CREATE TABLE price_list_item (
    id            TEXT PRIMARY KEY,
    tenant_id     TEXT NOT NULL REFERENCES tenants(id),
    price_list_id TEXT NOT NULL REFERENCES price_list(id) ON DELETE CASCADE,
    sku_id        TEXT NOT NULL REFERENCES skus(id),
    price         INTEGER NOT NULL CHECK (price > 0),
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL,
    CONSTRAINT uq_price_list_item_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_price_list_item_sku UNIQUE (tenant_id, price_list_id, sku_id),
    FOREIGN KEY (tenant_id, price_list_id) REFERENCES price_list(tenant_id, id),
    FOREIGN KEY (tenant_id, sku_id) REFERENCES skus(tenant_id, id)
);

CREATE INDEX idx_price_list_item_list
    ON price_list_item(tenant_id, price_list_id);

CREATE TABLE order_price_snapshot (
    id              TEXT PRIMARY KEY,
    tenant_id       TEXT NOT NULL REFERENCES tenants(id),
    order_type      TEXT NOT NULL CHECK (order_type IN ('purchase','sales')),
    order_id        TEXT NOT NULL,
    line_id         TEXT NOT NULL,
    price_source    TEXT NOT NULL CHECK (price_source IN ('input','price_list')),
    price_list_id   TEXT,
    price_list_code TEXT,
    price_list_name TEXT,
    rule            TEXT,
    resolved_price  INTEGER NOT NULL CHECK (resolved_price >= 0),
    resolved_at     TEXT NOT NULL,
    CONSTRAINT uq_order_price_snapshot_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_order_price_snapshot_line UNIQUE (tenant_id, order_type, line_id)
);

CREATE INDEX idx_order_price_snapshot_order
    ON order_price_snapshot(tenant_id, order_type, order_id);
