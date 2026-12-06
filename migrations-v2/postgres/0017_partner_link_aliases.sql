-- 商品往来单位关系：
-- 1) partner_id 允许为空，表示该别名对整个角色生效（不限具体往来单位）；
-- 2) 放开原有的 (tenant, product, partner, role) 唯一约束，允许同一商品编码保存多条别名。

ALTER TABLE product_partner_links ALTER COLUMN partner_id DROP NOT NULL;

-- 0005 已将该约束显式命名为 uq_product_partner_links_identity（不再依赖
-- PG 自动生成的 70 字节名称被截断后的不确定结果），这里按显式名精确删除。
ALTER TABLE product_partner_links
    DROP CONSTRAINT IF EXISTS uq_product_partner_links_identity;

CREATE UNIQUE INDEX uq_product_partner_links_alias ON product_partner_links (
    tenant_id,
    product_id,
    COALESCE(partner_id, '00000000-0000-0000-0000-000000000000'::uuid),
    partner_role,
    COALESCE(product_name, ''),
    COALESCE(product_code, '')
);

CREATE OR REPLACE FUNCTION validate_product_partner_link_role()
RETURNS TRIGGER AS $$
BEGIN
    -- 未指定具体往来单位时，仅按角色生效，无需校验单位角色
    IF NEW.partner_id IS NULL THEN
        RETURN NEW;
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM partners
        WHERE tenant_id = NEW.tenant_id AND id = NEW.partner_id AND active
          AND ((NEW.partner_role = 'supplier' AND is_supplier)
            OR (NEW.partner_role = 'customer' AND is_customer))
    ) THEN
        RAISE EXCEPTION 'partner role mismatch or inactive partner';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
