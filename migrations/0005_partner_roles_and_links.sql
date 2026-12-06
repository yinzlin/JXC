ALTER TABLE partners
    ADD COLUMN is_supplier BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN is_customer BOOLEAN NOT NULL DEFAULT FALSE;

UPDATE partners
SET is_supplier = kind = 'supplier',
    is_customer = kind = 'customer';

ALTER TABLE partners ADD CONSTRAINT partners_has_role CHECK (is_supplier OR is_customer);

CREATE TABLE product_partner_links (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    product_id UUID NOT NULL,
    partner_id UUID NOT NULL,
    partner_role TEXT NOT NULL CHECK (partner_role IN ('supplier', 'customer')),
    product_name TEXT CHECK (product_name IS NULL OR length(product_name) BETWEEN 1 AND 200),
    product_code TEXT CHECK (product_code IS NULL OR length(product_code) BETWEEN 1 AND 64),
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    -- 显式命名：PG 自动生成的名称长达 70 字节，会被截断到 63 字节，
    -- 导致后续迁移无法按完整名精确 DROP（见 0017 注释）。
    CONSTRAINT uq_product_partner_links_identity UNIQUE (tenant_id, product_id, partner_id, partner_role),
    FOREIGN KEY (tenant_id, product_id) REFERENCES products(tenant_id, id),
    FOREIGN KEY (tenant_id, partner_id) REFERENCES partners(tenant_id, id)
);

CREATE OR REPLACE FUNCTION validate_product_partner_link_role()
RETURNS TRIGGER AS $$
BEGIN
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

CREATE TRIGGER trg_product_partner_links_role
BEFORE INSERT OR UPDATE OF partner_id, partner_role ON product_partner_links
FOR EACH ROW EXECUTE FUNCTION validate_product_partner_link_role();

CREATE INDEX idx_product_partner_links_product ON product_partner_links(tenant_id, product_id, partner_role, active);
CREATE INDEX idx_product_partner_links_partner ON product_partner_links(tenant_id, partner_id, partner_role, active);
