-- Phase 1: 商品条码（EAN-13 / 电子秤称码）。
-- 一个商品可维护多条条码；租户内条码值唯一，扫码时可直接定位商品。

CREATE TABLE product_barcodes (
    id          UUID PRIMARY KEY,
    tenant_id   UUID NOT NULL REFERENCES tenants(id),
    product_id  UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    code_type   TEXT NOT NULL CHECK (code_type IN ('ean13', 'scale_plu')),
    code_value  TEXT NOT NULL CHECK (length(code_value) BETWEEN 1 AND 32),
    is_primary  BOOLEAN NOT NULL DEFAULT FALSE,
    active      BOOLEAN NOT NULL DEFAULT TRUE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, code_value)
);

CREATE INDEX idx_product_barcodes_product
    ON product_barcodes (tenant_id, product_id);

-- 每个商品最多一个启用的主条码
CREATE UNIQUE INDEX idx_product_barcodes_primary
    ON product_barcodes (tenant_id, product_id)
    WHERE is_primary AND active;
