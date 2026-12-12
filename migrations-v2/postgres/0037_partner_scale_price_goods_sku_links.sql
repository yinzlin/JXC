-- 往来单位商品名称/编码归属物料本体；电子秤 PLU 与价格策略归属默认 SKU。
-- 未建立旧商品→SKU 绑定的历史记录保持 NULL，旧 product_id 语义不变。

ALTER TABLE product_partner_links ADD COLUMN goods_id UUID;
ALTER TABLE product_scale_codes ADD COLUMN sku_id UUID;
ALTER TABLE price_strategies ADD COLUMN sku_id UUID;

UPDATE product_partner_links
SET goods_id = linked.goods_id
FROM (
    SELECT b.tenant_id, b.product_id, s.goods_id
    FROM product_sku_bindings b
    JOIN skus s ON s.tenant_id = b.tenant_id AND s.id = b.sku_id
) linked
WHERE product_partner_links.tenant_id = linked.tenant_id
  AND product_partner_links.product_id = linked.product_id
  AND product_partner_links.goods_id IS NULL;

UPDATE product_scale_codes
SET sku_id = b.sku_id
FROM product_sku_bindings b
WHERE product_scale_codes.tenant_id = b.tenant_id
  AND product_scale_codes.product_id = b.product_id
  AND product_scale_codes.sku_id IS NULL;

UPDATE price_strategies
SET sku_id = b.sku_id
FROM product_sku_bindings b
WHERE price_strategies.tenant_id = b.tenant_id
  AND price_strategies.product_id = b.product_id
  AND price_strategies.sku_id IS NULL;

CREATE INDEX idx_product_partner_links_goods
    ON product_partner_links(tenant_id, goods_id)
    WHERE goods_id IS NOT NULL;
CREATE INDEX idx_product_scale_codes_sku
    ON product_scale_codes(tenant_id, sku_id)
    WHERE sku_id IS NOT NULL;
CREATE INDEX idx_price_strategies_sku
    ON price_strategies(tenant_id, sku_id)
    WHERE sku_id IS NOT NULL;

ALTER TABLE product_partner_links
    ADD CONSTRAINT fk_product_partner_links_goods
    FOREIGN KEY (tenant_id, goods_id) REFERENCES goods(tenant_id, id);

ALTER TABLE product_scale_codes
    ADD CONSTRAINT fk_product_scale_codes_sku
    FOREIGN KEY (tenant_id, sku_id) REFERENCES skus(tenant_id, id);

ALTER TABLE price_strategies
    ADD CONSTRAINT fk_price_strategies_sku
    FOREIGN KEY (tenant_id, sku_id) REFERENCES skus(tenant_id, id);
