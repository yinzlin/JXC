-- 商品往来单位关系：
-- 1) partner_id 允许为空，表示该别名对整个角色生效（不限具体往来单位）；
-- 2) 放开原有的 (tenant, product, partner, role) 唯一约束，允许同一商品编码保存多条别名。
-- SQLite 无法直接删除表级 UNIQUE，需重建表。

CREATE TABLE product_partner_links_new (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    product_id TEXT NOT NULL,
    partner_id TEXT,
    partner_role TEXT NOT NULL CHECK (partner_role IN ('supplier', 'customer')),
    product_name TEXT CHECK (product_name IS NULL OR length(product_name) BETWEEN 1 AND 200),
    product_code TEXT CHECK (product_code IS NULL OR length(product_code) BETWEEN 1 AND 64),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    FOREIGN KEY (tenant_id, product_id) REFERENCES products(tenant_id, id),
    FOREIGN KEY (tenant_id, partner_id) REFERENCES partners(tenant_id, id)
);

INSERT INTO product_partner_links_new
    (id, tenant_id, product_id, partner_id, partner_role, product_name, product_code, active, created_at, updated_at)
SELECT id, tenant_id, product_id, partner_id, partner_role, product_name, product_code, active, created_at, updated_at
FROM product_partner_links;

DROP TABLE product_partner_links;
ALTER TABLE product_partner_links_new RENAME TO product_partner_links;

CREATE UNIQUE INDEX uq_product_partner_links_alias ON product_partner_links (
    tenant_id,
    product_id,
    COALESCE(partner_id, ''),
    partner_role,
    COALESCE(product_name, ''),
    COALESCE(product_code, '')
);

CREATE INDEX idx_product_partner_links_product ON product_partner_links(tenant_id, product_id, partner_role, active);
CREATE INDEX idx_product_partner_links_partner ON product_partner_links(tenant_id, partner_id, partner_role, active);

CREATE TRIGGER trg_product_partner_links_role_insert
BEFORE INSERT ON product_partner_links
WHEN NOT EXISTS (
    SELECT 1 FROM products p
    WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.product_id AND p.active = 1
) OR (
    NEW.partner_id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM partners p
        WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.partner_id AND p.active = 1
          AND ((NEW.partner_role = 'supplier' AND p.is_supplier = 1)
            OR (NEW.partner_role = 'customer' AND p.is_customer = 1))
    )
)
BEGIN SELECT RAISE(ABORT, 'product or partner role mismatch or inactive'); END;

CREATE TRIGGER trg_product_partner_links_role_update
BEFORE UPDATE OF product_id, partner_id, partner_role ON product_partner_links
WHEN NOT EXISTS (
    SELECT 1 FROM products p
    WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.product_id AND p.active = 1
) OR (
    NEW.partner_id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM partners p
        WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.partner_id AND p.active = 1
          AND ((NEW.partner_role = 'supplier' AND p.is_supplier = 1)
            OR (NEW.partner_role = 'customer' AND p.is_customer = 1))
    )
)
BEGIN SELECT RAISE(ABORT, 'product or partner role mismatch or inactive'); END;
