-- Phase 1: 商品条码（EAN-13 / 电子秤称码）。
-- 一个商品可维护多条条码；租户内条码值唯一，扫码时可直接定位商品。

CREATE TABLE product_barcodes (
    id          TEXT PRIMARY KEY,
    tenant_id   TEXT NOT NULL REFERENCES tenants(id),
    product_id  TEXT NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    code_type   TEXT NOT NULL CHECK (code_type IN ('ean13', 'scale_plu')),
    code_value  TEXT NOT NULL CHECK (length(code_value) BETWEEN 1 AND 32),
    is_primary  INTEGER NOT NULL DEFAULT 0 CHECK (is_primary IN (0, 1)),
    active      INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at  TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at  TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, code_value)
);

CREATE INDEX idx_product_barcodes_product
    ON product_barcodes (tenant_id, product_id);

CREATE UNIQUE INDEX idx_product_barcodes_primary
    ON product_barcodes (tenant_id, product_id)
    WHERE is_primary = 1 AND active = 1;
