-- Phase 2: 扩展条码类型检查约束（SQLite 需要重建表）。
CREATE TABLE product_barcodes_new (
    id          TEXT PRIMARY KEY,
    tenant_id   TEXT NOT NULL REFERENCES tenants(id),
    product_id  TEXT NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    code_type   TEXT NOT NULL CHECK (code_type IN ('ean13', 'ean8', 'upc_a', 'scale_plu', 'supplier', 'case')),
    code_value  TEXT NOT NULL CHECK (length(code_value) BETWEEN 1 AND 64),
    is_primary  INTEGER NOT NULL DEFAULT 0 CHECK (is_primary IN (0, 1)),
    active      INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    valid_from  TEXT,
    valid_to    TEXT,
    created_at  TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at  TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, code_value)
);

INSERT INTO product_barcodes_new (
    id, tenant_id, product_id, code_type, code_value, is_primary, active,
    valid_from, valid_to, created_at, updated_at
)
SELECT
    id, tenant_id, product_id, code_type, code_value, is_primary, active,
    valid_from, valid_to, created_at, updated_at
FROM product_barcodes;

DROP TABLE product_barcodes;
ALTER TABLE product_barcodes_new RENAME TO product_barcodes;

CREATE INDEX idx_product_barcodes_product
    ON product_barcodes (tenant_id, product_id);

CREATE UNIQUE INDEX idx_product_barcodes_primary
    ON product_barcodes (tenant_id, product_id)
    WHERE is_primary = 1 AND active = 1;
