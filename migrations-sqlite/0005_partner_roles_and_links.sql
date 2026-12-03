ALTER TABLE partners
    ADD COLUMN is_supplier INTEGER NOT NULL DEFAULT 0 CHECK (is_supplier IN (0, 1));
ALTER TABLE partners
    ADD COLUMN is_customer INTEGER NOT NULL DEFAULT 0 CHECK (is_customer IN (0, 1));

UPDATE partners
SET is_supplier = CASE WHEN kind = 'supplier' THEN 1 ELSE 0 END,
    is_customer = CASE WHEN kind = 'customer' THEN 1 ELSE 0 END;

CREATE TRIGGER trg_partners_has_role_insert
BEFORE INSERT ON partners
WHEN NEW.is_supplier = 0 AND NEW.is_customer = 0
BEGIN SELECT RAISE(ABORT, 'partner must have at least one role'); END;
CREATE TRIGGER trg_partners_has_role_update
BEFORE UPDATE OF is_supplier, is_customer ON partners
WHEN NEW.is_supplier = 0 AND NEW.is_customer = 0
BEGIN SELECT RAISE(ABORT, 'partner must have at least one role'); END;

CREATE TABLE product_partner_links (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    product_id TEXT NOT NULL,
    partner_id TEXT NOT NULL,
    partner_role TEXT NOT NULL CHECK (partner_role IN ('supplier', 'customer')),
    product_name TEXT CHECK (product_name IS NULL OR length(product_name) BETWEEN 1 AND 200),
    product_code TEXT CHECK (product_code IS NULL OR length(product_code) BETWEEN 1 AND 64),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, product_id, partner_id, partner_role),
    FOREIGN KEY (tenant_id, product_id) REFERENCES products(tenant_id, id),
    FOREIGN KEY (tenant_id, partner_id) REFERENCES partners(tenant_id, id)
);
CREATE TRIGGER trg_product_partner_links_role_insert
BEFORE INSERT ON product_partner_links
WHEN NOT EXISTS (
    SELECT 1 FROM partners p
    WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.partner_id AND p.active = 1
      AND ((NEW.partner_role = 'supplier' AND p.is_supplier = 1)
        OR (NEW.partner_role = 'customer' AND p.is_customer = 1))
) OR NOT EXISTS (
    SELECT 1 FROM products p
    WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.product_id AND p.active = 1
)
BEGIN SELECT RAISE(ABORT, 'product or partner role mismatch or inactive'); END;
CREATE TRIGGER trg_product_partner_links_role_update
BEFORE UPDATE OF product_id, partner_id, partner_role ON product_partner_links
WHEN NOT EXISTS (
    SELECT 1 FROM partners p
    WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.partner_id AND p.active = 1
      AND ((NEW.partner_role = 'supplier' AND p.is_supplier = 1)
        OR (NEW.partner_role = 'customer' AND p.is_customer = 1))
) OR NOT EXISTS (
    SELECT 1 FROM products p
    WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.product_id AND p.active = 1
)
BEGIN SELECT RAISE(ABORT, 'product or partner role mismatch or inactive'); END;

CREATE INDEX idx_product_partner_links_product ON product_partner_links(tenant_id, product_id, partner_role, active);
CREATE INDEX idx_product_partner_links_partner ON product_partner_links(tenant_id, partner_id, partner_role, active);
