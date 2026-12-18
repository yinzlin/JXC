-- Task 14 price lists: deterministic price resolution and order snapshots.
-- PostgreSQL stores prices as decimal fractions; effective periods are TIMESTAMPTZ.
CREATE TABLE price_list (
    id             UUID PRIMARY KEY,
    tenant_id      UUID NOT NULL REFERENCES tenants(id),
    code           VARCHAR(64) NOT NULL CHECK (char_length(btrim(code)) BETWEEN 1 AND 64),
    name           VARCHAR(128) NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 128),
    kind           VARCHAR(16) NOT NULL CHECK (kind IN ('purchase','sales')),
    partner_id     UUID REFERENCES partners(id),
    partner_role   VARCHAR(16) CHECK (partner_role IS NULL OR partner_role IN ('supplier','customer')),
    channel        VARCHAR(64) CHECK (channel IS NULL OR char_length(btrim(channel)) BETWEEN 1 AND 64),
    priority       INTEGER NOT NULL DEFAULT 0 CHECK (priority BETWEEN -100000 AND 100000),
    effective_from TIMESTAMPTZ NOT NULL,
    effective_to   TIMESTAMPTZ,
    active         BOOLEAN NOT NULL DEFAULT TRUE,
    remark         VARCHAR(1000),
    created_at     TIMESTAMPTZ NOT NULL,
    updated_at     TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_price_list_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_price_list_code UNIQUE (tenant_id, code),
    CONSTRAINT ck_price_list_period CHECK (effective_to IS NULL OR effective_to >= effective_from),
    FOREIGN KEY (tenant_id, partner_id) REFERENCES partners(tenant_id, id)
);

CREATE INDEX idx_price_list_resolution
    ON price_list(tenant_id, kind, active, effective_from, effective_to);

CREATE TABLE price_list_item (
    id            UUID PRIMARY KEY,
    tenant_id     UUID NOT NULL REFERENCES tenants(id),
    price_list_id UUID NOT NULL REFERENCES price_list(id) ON DELETE CASCADE,
    sku_id        UUID NOT NULL REFERENCES skus(id),
    price         NUMERIC(18, 6) NOT NULL CHECK (price > 0),
    created_at    TIMESTAMPTZ NOT NULL,
    updated_at    TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_price_list_item_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_price_list_item_sku UNIQUE (tenant_id, price_list_id, sku_id),
    FOREIGN KEY (tenant_id, price_list_id) REFERENCES price_list(tenant_id, id),
    FOREIGN KEY (tenant_id, sku_id) REFERENCES skus(tenant_id, id)
);

CREATE INDEX idx_price_list_item_list
    ON price_list_item(tenant_id, price_list_id);

CREATE TABLE order_price_snapshot (
    id              UUID PRIMARY KEY,
    tenant_id       UUID NOT NULL REFERENCES tenants(id),
    order_type      VARCHAR(16) NOT NULL CHECK (order_type IN ('purchase','sales')),
    order_id        UUID NOT NULL,
    line_id         UUID NOT NULL,
    price_source    VARCHAR(16) NOT NULL CHECK (price_source IN ('input','price_list')),
    price_list_id   UUID,
    price_list_code VARCHAR(64),
    price_list_name VARCHAR(128),
    rule            VARCHAR(256),
    resolved_price  NUMERIC(18, 6) NOT NULL CHECK (resolved_price >= 0),
    resolved_at     TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_order_price_snapshot_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_order_price_snapshot_line UNIQUE (tenant_id, order_type, line_id)
);

CREATE INDEX idx_order_price_snapshot_order
    ON order_price_snapshot(tenant_id, order_type, order_id);
