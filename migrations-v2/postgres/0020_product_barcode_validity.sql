-- Phase 2: 条码有效期。
ALTER TABLE product_barcodes ADD COLUMN valid_from DATE;
ALTER TABLE product_barcodes ADD COLUMN valid_to DATE;

ALTER TABLE product_barcodes
    ADD CONSTRAINT product_barcodes_valid_range
    CHECK (valid_from IS NULL OR valid_to IS NULL OR valid_from <= valid_to);
