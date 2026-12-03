-- Phase 2: 条码有效期。
ALTER TABLE product_barcodes ADD COLUMN valid_from TEXT;
ALTER TABLE product_barcodes ADD COLUMN valid_to TEXT;
