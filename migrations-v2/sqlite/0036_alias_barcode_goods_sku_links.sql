-- 旧商品别名归属物料本体，旧商品条码归属默认 SKU。
-- 关联均可空：尚未建立 product_sku_bindings 的历史商品继续走旧 product_id 链路。

ALTER TABLE product_aliases ADD COLUMN goods_id TEXT;
ALTER TABLE product_barcodes ADD COLUMN sku_id TEXT;

-- 历史 rename 别名按既有规则不可更新；本迁移只补新增的归属列，
-- 因此在回填期间临时移除该保护，完成后按 0012 原定义重建。
DROP TRIGGER IF EXISTS product_aliases_rename_no_update;

UPDATE product_aliases
SET goods_id = (
    SELECT s.goods_id
    FROM product_sku_bindings b
    JOIN skus s ON s.tenant_id = b.tenant_id AND s.id = b.sku_id
    WHERE b.tenant_id = product_aliases.tenant_id
      AND b.product_id = product_aliases.owner_id
)
WHERE goods_id IS NULL;

CREATE TRIGGER product_aliases_rename_no_update
BEFORE UPDATE ON product_aliases WHEN OLD.source = 'rename'
BEGIN SELECT RAISE(ABORT, 'rename aliases are immutable'); END;

UPDATE product_barcodes
SET sku_id = (
    SELECT b.sku_id
    FROM product_sku_bindings b
    WHERE b.tenant_id = product_barcodes.tenant_id
      AND b.product_id = product_barcodes.product_id
)
WHERE sku_id IS NULL;

CREATE INDEX idx_product_aliases_goods
    ON product_aliases(tenant_id, goods_id)
    WHERE goods_id IS NOT NULL;
CREATE INDEX idx_product_barcodes_sku
    ON product_barcodes(tenant_id, sku_id)
    WHERE sku_id IS NOT NULL;

-- SQLite 的 ALTER TABLE 不能补复合外键，使用触发器保证关联不跨租户。
CREATE TRIGGER trg_product_aliases_goods_link_insert
BEFORE INSERT ON product_aliases
FOR EACH ROW
WHEN NEW.goods_id IS NOT NULL
 AND NOT EXISTS (
     SELECT 1 FROM goods g
     WHERE g.tenant_id = NEW.tenant_id AND g.id = NEW.goods_id
 )
BEGIN
    SELECT RAISE(ABORT, 'alias goods must belong to the same tenant');
END;

CREATE TRIGGER trg_product_aliases_goods_link_update
BEFORE UPDATE OF tenant_id, goods_id ON product_aliases
FOR EACH ROW
WHEN NEW.goods_id IS NOT NULL
 AND NOT EXISTS (
     SELECT 1 FROM goods g
     WHERE g.tenant_id = NEW.tenant_id AND g.id = NEW.goods_id
 )
BEGIN
    SELECT RAISE(ABORT, 'alias goods must belong to the same tenant');
END;

CREATE TRIGGER trg_product_barcodes_sku_link_insert
BEFORE INSERT ON product_barcodes
FOR EACH ROW
WHEN NEW.sku_id IS NOT NULL
 AND NOT EXISTS (
     SELECT 1 FROM skus s
     WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.sku_id
 )
BEGIN
    SELECT RAISE(ABORT, 'barcode sku must belong to the same tenant');
END;

CREATE TRIGGER trg_product_barcodes_sku_link_update
BEFORE UPDATE OF tenant_id, sku_id ON product_barcodes
FOR EACH ROW
WHEN NEW.sku_id IS NOT NULL
 AND NOT EXISTS (
     SELECT 1 FROM skus s
     WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.sku_id
 )
BEGIN
    SELECT RAISE(ABORT, 'barcode sku must belong to the same tenant');
END;
