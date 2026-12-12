-- 旧商品图片迁移到物料本体。仅补空图，不覆盖物料已维护的图片；
-- 同一物料绑定多个旧商品时按绑定时间、商品 ID 稳定选择一张非空图片。

UPDATE goods
SET image_url = (
    SELECT p.image_url
    FROM product_sku_bindings b
    JOIN products p ON p.tenant_id = b.tenant_id AND p.id = b.product_id
    JOIN skus s ON s.tenant_id = b.tenant_id AND s.id = b.sku_id
    WHERE b.tenant_id = goods.tenant_id
      AND s.goods_id = goods.id
      AND p.image_url IS NOT NULL
      AND length(trim(p.image_url)) BETWEEN 1 AND 4000000
    ORDER BY b.created_at, b.product_id
    LIMIT 1
),
updated_at = STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE (goods.image_url IS NULL OR length(trim(goods.image_url)) = 0)
  AND EXISTS (
      SELECT 1
      FROM product_sku_bindings b
      JOIN products p ON p.tenant_id = b.tenant_id AND p.id = b.product_id
      JOIN skus s ON s.tenant_id = b.tenant_id AND s.id = b.sku_id
      WHERE b.tenant_id = goods.tenant_id
        AND s.goods_id = goods.id
        AND p.image_url IS NOT NULL
        AND length(trim(p.image_url)) BETWEEN 1 AND 4000000
  );
