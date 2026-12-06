ALTER TABLE products ADD UNIQUE (tenant_id, id);
ALTER TABLE partners ADD UNIQUE (tenant_id, id);
ALTER TABLE warehouses ADD UNIQUE (tenant_id, id);

CREATE TABLE product_categories (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    parent_id UUID,
    kind TEXT NOT NULL DEFAULT 'product' CHECK (kind = 'product'),
    code TEXT NOT NULL CHECK (length(code) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    sort_order INTEGER NOT NULL DEFAULT 0,
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, id, kind),
    UNIQUE (tenant_id, code),
    CHECK (parent_id IS NULL OR parent_id <> id),
    FOREIGN KEY (tenant_id, parent_id, kind)
        REFERENCES product_categories(tenant_id, id, kind)
);

CREATE TABLE partner_categories (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    parent_id UUID,
    kind TEXT NOT NULL DEFAULT 'partner' CHECK (kind = 'partner'),
    code TEXT NOT NULL CHECK (length(code) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    sort_order INTEGER NOT NULL DEFAULT 0,
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, id, kind),
    UNIQUE (tenant_id, code),
    CHECK (parent_id IS NULL OR parent_id <> id),
    FOREIGN KEY (tenant_id, parent_id, kind)
        REFERENCES partner_categories(tenant_id, id, kind)
);

CREATE TABLE warehouse_categories (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    parent_id UUID,
    kind TEXT NOT NULL DEFAULT 'warehouse' CHECK (kind = 'warehouse'),
    code TEXT NOT NULL CHECK (length(code) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    sort_order INTEGER NOT NULL DEFAULT 0,
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, id, kind),
    UNIQUE (tenant_id, code),
    CHECK (parent_id IS NULL OR parent_id <> id),
    FOREIGN KEY (tenant_id, parent_id, kind)
        REFERENCES warehouse_categories(tenant_id, id, kind)
);

ALTER TABLE products
    ADD COLUMN category_id UUID,
    ADD FOREIGN KEY (tenant_id, category_id)
        REFERENCES product_categories(tenant_id, id);
ALTER TABLE partners
    ADD COLUMN category_id UUID,
    ADD FOREIGN KEY (tenant_id, category_id)
        REFERENCES partner_categories(tenant_id, id);
ALTER TABLE warehouses
    ADD COLUMN category_id UUID,
    ADD FOREIGN KEY (tenant_id, category_id)
        REFERENCES warehouse_categories(tenant_id, id);
CREATE INDEX idx_product_categories_tree ON product_categories(tenant_id, parent_id, sort_order, id);
CREATE INDEX idx_partner_categories_tree ON partner_categories(tenant_id, parent_id, sort_order, id);
CREATE INDEX idx_warehouse_categories_tree ON warehouse_categories(tenant_id, parent_id, sort_order, id);

CREATE TABLE product_name_history (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL,
    owner_id UUID NOT NULL,
    old_name TEXT NOT NULL CHECK (length(old_name) BETWEEN 1 AND 200),
    changed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    changed_by UUID REFERENCES users(id),
    reason TEXT,
    FOREIGN KEY (tenant_id, owner_id) REFERENCES products(tenant_id, id)
);
CREATE TABLE partner_name_history (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL,
    owner_id UUID NOT NULL,
    old_name TEXT NOT NULL CHECK (length(old_name) BETWEEN 1 AND 200),
    changed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    changed_by UUID REFERENCES users(id),
    reason TEXT,
    FOREIGN KEY (tenant_id, owner_id) REFERENCES partners(tenant_id, id)
);
CREATE TABLE warehouse_name_history (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL,
    owner_id UUID NOT NULL,
    old_name TEXT NOT NULL CHECK (length(old_name) BETWEEN 1 AND 200),
    changed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    changed_by UUID REFERENCES users(id),
    reason TEXT,
    FOREIGN KEY (tenant_id, owner_id) REFERENCES warehouses(tenant_id, id)
);

CREATE TABLE product_aliases (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL,
    owner_id UUID NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, owner_id, name),
    FOREIGN KEY (tenant_id, owner_id) REFERENCES products(tenant_id, id)
);
CREATE TABLE partner_aliases (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL,
    owner_id UUID NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, owner_id, name),
    FOREIGN KEY (tenant_id, owner_id) REFERENCES partners(tenant_id, id)
);
CREATE TABLE warehouse_aliases (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL,
    owner_id UUID NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, owner_id, name),
    FOREIGN KEY (tenant_id, owner_id) REFERENCES warehouses(tenant_id, id)
);

CREATE INDEX idx_product_name_history_owner ON product_name_history(tenant_id, owner_id, changed_at DESC);
CREATE INDEX idx_partner_name_history_owner ON partner_name_history(tenant_id, owner_id, changed_at DESC);
CREATE INDEX idx_warehouse_name_history_owner ON warehouse_name_history(tenant_id, owner_id, changed_at DESC);
CREATE INDEX idx_product_aliases_owner ON product_aliases(tenant_id, owner_id, active);
CREATE INDEX idx_partner_aliases_owner ON partner_aliases(tenant_id, owner_id, active);
CREATE INDEX idx_warehouse_aliases_owner ON warehouse_aliases(tenant_id, owner_id, active);



CREATE INDEX idx_products_category ON products(tenant_id, category_id);
CREATE INDEX idx_partners_category ON partners(tenant_id, category_id);
CREATE INDEX idx_warehouses_category ON warehouses(tenant_id, category_id);

CREATE OR REPLACE FUNCTION prevent_name_history_mutation()
RETURNS TRIGGER AS $$
BEGIN
    RAISE EXCEPTION 'name history is immutable';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trg_product_name_history_immutable BEFORE UPDATE OR DELETE ON product_name_history
    FOR EACH ROW EXECUTE FUNCTION prevent_name_history_mutation();
CREATE TRIGGER trg_partner_name_history_immutable BEFORE UPDATE OR DELETE ON partner_name_history
    FOR EACH ROW EXECUTE FUNCTION prevent_name_history_mutation();
CREATE TRIGGER trg_warehouse_name_history_immutable BEFORE UPDATE OR DELETE ON warehouse_name_history
    FOR EACH ROW EXECUTE FUNCTION prevent_name_history_mutation();
