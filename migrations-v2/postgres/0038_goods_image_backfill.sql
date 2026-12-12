-- 旧商品图片迁移到物料本体。仅补空图，不覆盖物料已维护的图片；
-- 同一物料绑定多个旧商品时按绑定时间、商品 ID 稳定选择一张非空图片。

UPDATE goods g
SET image_url = linked.image_url,
    updated_at = NOW()
FROM (
    SELECT DISTINCT ON (s.goods_id)
           s.tenant_id, s.goods_id, p.image_url
    FROM product_sku_bindings b
    JOIN products p ON p.tenant_id = b.tenant_id AND p.id = b.product_id
    JOIN skus s ON s.tenant_id = b.tenant_id AND s.id = b.sku_id
    WHERE p.image_url IS NOT NULL
      AND length(btrim(p.image_url)) BETWEEN 1 AND 4000000
    ORDER BY s.goods_id, b.created_at, b.product_id
) linked
WHERE g.tenant_id = linked.tenant_id
  AND g.id = linked.goods_id
  AND (g.image_url IS NULL OR length(btrim(g.image_url)) = 0);
