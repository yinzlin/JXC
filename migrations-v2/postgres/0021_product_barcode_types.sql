-- Phase 2: 扩展条码类型检查约束。
ALTER TABLE product_barcodes DROP CONSTRAINT product_barcodes_code_type_check;
ALTER TABLE product_barcodes
    ADD CONSTRAINT product_barcodes_code_type_check
    CHECK (code_type IN ('ean13', 'ean8', 'upc_a', 'scale_plu', 'supplier', 'case'));
