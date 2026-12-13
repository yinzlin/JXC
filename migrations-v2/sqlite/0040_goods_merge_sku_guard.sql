-- 合并后的物料只保留审计身份，不再接受新的 SKU 或从其他物料移入 SKU。
-- 历史单据引用的是 sku.id，不依赖 skus.goods_id，因此无需也不能通过删除 SKU 处理。

CREATE TRIGGER trg_skus_reject_merged_goods_insert
BEFORE INSERT ON skus
FOR EACH ROW
WHEN EXISTS (
    SELECT 1 FROM goods g
    WHERE g.tenant_id = NEW.tenant_id
      AND g.id = NEW.goods_id
      AND g.merged_to_goods_id IS NOT NULL
)
BEGIN
    SELECT RAISE(ABORT, '不能向已合并物料新增 SKU');
END;

CREATE TRIGGER trg_skus_reject_merged_goods_move
BEFORE UPDATE OF goods_id ON skus
FOR EACH ROW
WHEN EXISTS (
    SELECT 1 FROM goods g
    WHERE g.tenant_id = NEW.tenant_id
      AND g.id = NEW.goods_id
      AND g.merged_to_goods_id IS NOT NULL
)
BEGIN
    SELECT RAISE(ABORT, '不能把 SKU 移入已合并物料');
END;
