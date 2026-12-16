-- Extend opening_stock_lines with v2 ledger dimensions (sku + batch + expiry)
-- and backfill from existing product_sku_bindings.

ALTER TABLE opening_stock_lines ADD COLUMN sku_id TEXT;
ALTER TABLE opening_stock_lines ADD COLUMN batch_no TEXT NOT NULL DEFAULT '' CHECK (length(batch_no) <= 64);
ALTER TABLE opening_stock_lines ADD COLUMN expire_date TEXT CHECK (expire_date IS NULL OR length(expire_date) = 10);
ALTER TABLE opening_stock_lines ADD COLUMN sku_qty INTEGER NOT NULL DEFAULT 0;
ALTER TABLE opening_stock_lines ADD COLUMN sku_unit_cost INTEGER NOT NULL DEFAULT 0;

-- Backfill sku_id for rows whose product already has a product_sku_bindings bridge
UPDATE opening_stock_lines
SET sku_id = (
    SELECT sku_id FROM product_sku_bindings b
    WHERE b.tenant_id = opening_stock_lines.tenant_id
      AND b.product_id = opening_stock_lines.product_id
)
WHERE sku_id IS NULL
  AND EXISTS (
    SELECT 1 FROM product_sku_bindings b
    WHERE b.tenant_id = opening_stock_lines.tenant_id
      AND b.product_id = opening_stock_lines.product_id
  );

-- Index for reading by sku in v2 ledger joins
CREATE INDEX IF NOT EXISTS idx_opening_stock_lines_sku
    ON opening_stock_lines(tenant_id, sku_id);
