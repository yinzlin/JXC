-- 往来单位商品名称/编码归属物料本体；电子秤 PLU 与价格策略归属默认 SKU。
-- 关联均可空：尚未建立 product_sku_bindings 的历史商品继续走旧 product_id 链路。

ALTER TABLE product_partner_links ADD COLUMN goods_id TEXT;
ALTER TABLE product_scale_codes ADD COLUMN sku_id TEXT;
ALTER TABLE price_strategies ADD COLUMN sku_id TEXT;

UPDATE product_partner_links
SET goods_id = (
    SELECT s.goods_id
    FROM product_sku_bindings b
    JOIN skus s ON s.tenant_id = b.tenant_id AND s.id = b.sku_id
    WHERE b.tenant_id = product_partner_links.tenant_id
      AND b.product_id = product_partner_links.product_id
)
WHERE goods_id IS NULL;

UPDATE product_scale_codes
SET sku_id = (
    SELECT b.sku_id
    FROM product_sku_bindings b
    WHERE b.tenant_id = product_scale_codes.tenant_id
      AND b.product_id = product_scale_codes.product_id
)
WHERE sku_id IS NULL;

UPDATE price_strategies
SET sku_id = (
    SELECT b.sku_id
    FROM product_sku_bindings b
    WHERE b.tenant_id = price_strategies.tenant_id
      AND b.product_id = price_strategies.product_id
)
WHERE sku_id IS NULL;

CREATE INDEX idx_product_partner_links_goods
    ON product_partner_links(tenant_id, goods_id)
    WHERE goods_id IS NOT NULL;
CREATE INDEX idx_product_scale_codes_sku
    ON product_scale_codes(tenant_id, sku_id)
    WHERE sku_id IS NOT NULL;
CREATE INDEX idx_price_strategies_sku
    ON price_strategies(tenant_id, sku_id)
    WHERE sku_id IS NOT NULL;

-- SQLite 的 ALTER TABLE 不能补复合外键，使用触发器保证关联不跨租户。
CREATE TRIGGER trg_product_partner_links_goods_link_insert
BEFORE INSERT ON product_partner_links
FOR EACH ROW
WHEN NEW.goods_id IS NOT NULL
 AND NOT EXISTS (
     SELECT 1 FROM goods g
     WHERE g.tenant_id = NEW.tenant_id AND g.id = NEW.goods_id
 )
BEGIN
    SELECT RAISE(ABORT, 'partner link goods must belong to the same tenant');
END;

CREATE TRIGGER trg_product_partner_links_goods_link_update
BEFORE UPDATE OF tenant_id, goods_id ON product_partner_links
FOR EACH ROW
WHEN NEW.goods_id IS NOT NULL
 AND NOT EXISTS (
     SELECT 1 FROM goods g
     WHERE g.tenant_id = NEW.tenant_id AND g.id = NEW.goods_id
 )
BEGIN
    SELECT RAISE(ABORT, 'partner link goods must belong to the same tenant');
END;

CREATE TRIGGER trg_product_scale_codes_sku_link_insert
BEFORE INSERT ON product_scale_codes
FOR EACH ROW
WHEN NEW.sku_id IS NOT NULL
 AND NOT EXISTS (
     SELECT 1 FROM skus s
     WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.sku_id
 )
BEGIN
    SELECT RAISE(ABORT, 'scale code sku must belong to the same tenant');
END;

CREATE TRIGGER trg_product_scale_codes_sku_link_update
BEFORE UPDATE OF tenant_id, sku_id ON product_scale_codes
FOR EACH ROW
WHEN NEW.sku_id IS NOT NULL
 AND NOT EXISTS (
     SELECT 1 FROM skus s
     WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.sku_id
 )
BEGIN
    SELECT RAISE(ABORT, 'scale code sku must belong to the same tenant');
END;

CREATE TRIGGER trg_price_strategies_sku_link_insert
BEFORE INSERT ON price_strategies
FOR EACH ROW
WHEN NEW.sku_id IS NOT NULL
 AND NOT EXISTS (
     SELECT 1 FROM skus s
     WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.sku_id
 )
BEGIN
    SELECT RAISE(ABORT, 'price strategy sku must belong to the same tenant');
END;

CREATE TRIGGER trg_price_strategies_sku_link_update
BEFORE UPDATE OF tenant_id, sku_id ON price_strategies
FOR EACH ROW
WHEN NEW.sku_id IS NOT NULL
 AND NOT EXISTS (
     SELECT 1 FROM skus s
     WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.sku_id
 )
BEGIN
    SELECT RAISE(ABORT, 'price strategy sku must belong to the same tenant');
END;
