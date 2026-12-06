-- 价格策略：进价策略（供应商-商品时间段供货价）+ 售价策略（客户-商品时间段售价）
-- 与 migrations-sqlite/0023_price_strategies.sql 结构对齐
CREATE TABLE price_strategies (
    id              UUID PRIMARY KEY,
    tenant_id       UUID NOT NULL REFERENCES tenants(id),
    kind            TEXT NOT NULL CHECK (kind IN ('purchase', 'sales')),
    product_id      UUID NOT NULL REFERENCES products(id),
    partner_id      UUID REFERENCES partners(id),
    partner_role    TEXT,
    price           NUMERIC(18, 4) NOT NULL CHECK (price > 0),
    effective_from  TIMESTAMPTZ NOT NULL,
    effective_to    TIMESTAMPTZ,
    remark          TEXT,
    active          BOOLEAN NOT NULL DEFAULT TRUE,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_price_strategies_tenant ON price_strategies (tenant_id, kind);
CREATE INDEX idx_price_strategies_product ON price_strategies (tenant_id, product_id);
CREATE INDEX idx_price_strategies_partner ON price_strategies (tenant_id, partner_id);
