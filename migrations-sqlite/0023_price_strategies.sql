-- 价格策略：进价策略（供应商-商品时间段供货价）+ 售价策略（客户-商品时间段售价）
CREATE TABLE price_strategies (
    id              TEXT PRIMARY KEY,
    tenant_id       TEXT NOT NULL REFERENCES tenants(id),
    kind            TEXT NOT NULL CHECK (kind IN ('purchase', 'sales')),
    product_id      TEXT NOT NULL REFERENCES products(id),
    partner_id      TEXT REFERENCES partners(id),
    partner_role    TEXT,
    price           TEXT NOT NULL,
    effective_from  TEXT NOT NULL,
    effective_to    TEXT,
    remark          TEXT,
    active          INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at      TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at      TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX idx_price_strategies_tenant ON price_strategies (tenant_id, kind);
CREATE INDEX idx_price_strategies_product ON price_strategies (tenant_id, product_id);
CREATE INDEX idx_price_strategies_partner ON price_strategies (tenant_id, partner_id);
