-- 旧商品别名归属物料本体，旧商品条码归属默认 SKU。
-- 未建立旧商品→SKU 绑定的历史记录保持 NULL，旧 product_id 语义不变。

ALTER TABLE product_aliases ADD COLUMN goods_id UUID;
ALTER TABLE product_barcodes ADD COLUMN sku_id UUID;

UPDATE product_aliases
SET goods_id = linked.goods_id
FROM (
    SELECT b.tenant_id, b.product_id, s.goods_id
    FROM product_sku_bindings b
    JOIN skus s ON s.tenant_id = b.tenant_id AND s.id = b.sku_id
) linked
WHERE product_aliases.tenant_id = linked.tenant_id
  AND product_aliases.owner_id = linked.product_id
  AND product_aliases.goods_id IS NULL;

UPDATE product_barcodes
SET sku_id = b.sku_id
FROM product_sku_bindings b
WHERE product_barcodes.tenant_id = b.tenant_id
  AND product_barcodes.product_id = b.product_id
  AND product_barcodes.sku_id IS NULL;

CREATE INDEX idx_product_aliases_goods
    ON product_aliases(tenant_id, goods_id)
    WHERE goods_id IS NOT NULL;
CREATE INDEX idx_product_barcodes_sku
    ON product_barcodes(tenant_id, sku_id)
    WHERE sku_id IS NOT NULL;

ALTER TABLE product_aliases
    ADD CONSTRAINT fk_product_aliases_goods
    FOREIGN KEY (tenant_id, goods_id) REFERENCES goods(tenant_id, id);

ALTER TABLE product_barcodes
    ADD CONSTRAINT fk_product_barcodes_sku
    FOREIGN KEY (tenant_id, sku_id) REFERENCES skus(tenant_id, id);
