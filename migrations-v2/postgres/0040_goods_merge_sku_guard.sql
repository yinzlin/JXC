-- 合并后的物料只保留审计身份，不再接受新的 SKU 或从其他物料移入 SKU。
-- 历史单据引用的是 sku.id，不依赖 skus.goods_id，因此无需也不能通过删除 SKU 处理。

CREATE OR REPLACE FUNCTION reject_sku_under_merged_goods()
RETURNS TRIGGER AS $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM goods g
        WHERE g.tenant_id = NEW.tenant_id
          AND g.id = NEW.goods_id
          AND g.merged_to_goods_id IS NOT NULL
    ) THEN
        RAISE EXCEPTION '不能向已合并物料新增或移入 SKU' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trg_skus_reject_merged_goods
BEFORE INSERT OR UPDATE OF goods_id ON skus
FOR EACH ROW
EXECUTE FUNCTION reject_sku_under_merged_goods();
