CREATE TABLE product_categories (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    parent_id TEXT,
    kind TEXT NOT NULL DEFAULT 'product' CHECK (kind = 'product'),
    code TEXT NOT NULL CHECK (length(code) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    sort_order INTEGER NOT NULL DEFAULT 0,
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, id, kind),
    UNIQUE (tenant_id, code),
    CHECK (parent_id IS NULL OR parent_id <> id),
    FOREIGN KEY (tenant_id, parent_id, kind)
        REFERENCES product_categories(tenant_id, id, kind)
);
CREATE TABLE partner_categories (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    parent_id TEXT,
    kind TEXT NOT NULL DEFAULT 'partner' CHECK (kind = 'partner'),
    code TEXT NOT NULL CHECK (length(code) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    sort_order INTEGER NOT NULL DEFAULT 0,
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, id, kind),
    UNIQUE (tenant_id, code),
    CHECK (parent_id IS NULL OR parent_id <> id),
    FOREIGN KEY (tenant_id, parent_id, kind)
        REFERENCES partner_categories(tenant_id, id, kind)
);
CREATE TABLE warehouse_categories (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    parent_id TEXT,
    kind TEXT NOT NULL DEFAULT 'warehouse' CHECK (kind = 'warehouse'),
    code TEXT NOT NULL CHECK (length(code) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    sort_order INTEGER NOT NULL DEFAULT 0,
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, id, kind),
    UNIQUE (tenant_id, code),
    CHECK (parent_id IS NULL OR parent_id <> id),
    FOREIGN KEY (tenant_id, parent_id, kind)
        REFERENCES warehouse_categories(tenant_id, id, kind)
);
CREATE INDEX idx_product_categories_tree ON product_categories(tenant_id, parent_id, sort_order, id);
CREATE INDEX idx_partner_categories_tree ON partner_categories(tenant_id, parent_id, sort_order, id);
CREATE INDEX idx_warehouse_categories_tree ON warehouse_categories(tenant_id, parent_id, sort_order, id);

CREATE TABLE product_name_history (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    old_name TEXT NOT NULL CHECK (length(old_name) BETWEEN 1 AND 200),
    changed_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    changed_by TEXT REFERENCES users(id),
    reason TEXT,
    FOREIGN KEY (tenant_id, owner_id) REFERENCES products(tenant_id, id)
);
CREATE TABLE partner_name_history (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    old_name TEXT NOT NULL CHECK (length(old_name) BETWEEN 1 AND 200),
    changed_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    changed_by TEXT REFERENCES users(id),
    reason TEXT,
    FOREIGN KEY (tenant_id, owner_id) REFERENCES partners(tenant_id, id)
);
CREATE TABLE warehouse_name_history (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    old_name TEXT NOT NULL CHECK (length(old_name) BETWEEN 1 AND 200),
    changed_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    changed_by TEXT REFERENCES users(id),
    reason TEXT,
    FOREIGN KEY (tenant_id, owner_id) REFERENCES warehouses(tenant_id, id)
);
CREATE TABLE product_aliases (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, owner_id, name),
    FOREIGN KEY (tenant_id, owner_id) REFERENCES products(tenant_id, id)
);
CREATE TABLE partner_aliases (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, owner_id, name),
    FOREIGN KEY (tenant_id, owner_id) REFERENCES partners(tenant_id, id)
);
CREATE TABLE warehouse_aliases (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, owner_id, name),
    FOREIGN KEY (tenant_id, owner_id) REFERENCES warehouses(tenant_id, id)
);
CREATE INDEX idx_product_name_history_owner ON product_name_history(tenant_id, owner_id, changed_at DESC);
CREATE INDEX idx_partner_name_history_owner ON partner_name_history(tenant_id, owner_id, changed_at DESC);
CREATE INDEX idx_warehouse_name_history_owner ON warehouse_name_history(tenant_id, owner_id, changed_at DESC);
CREATE INDEX idx_product_aliases_owner ON product_aliases(tenant_id, owner_id, active);
CREATE INDEX idx_partner_aliases_owner ON partner_aliases(tenant_id, owner_id, active);
CREATE INDEX idx_warehouse_aliases_owner ON warehouse_aliases(tenant_id, owner_id, active);

PRAGMA defer_foreign_keys = ON;

CREATE TABLE products_v4 (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    sku TEXT NOT NULL,
    name TEXT NOT NULL,
    specification TEXT,
    unit TEXT NOT NULL,
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    metadata TEXT NOT NULL DEFAULT '{}'
        CHECK (json_valid(metadata) AND json_type(metadata) = 'object' AND length(metadata) <= 16384),
    category_id TEXT,
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, sku),
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, category_id) REFERENCES product_categories(tenant_id, id)
);
INSERT INTO products_v4 (
    id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at
) SELECT id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at
FROM products;
DROP TABLE products;
ALTER TABLE products_v4 RENAME TO products;
CREATE INDEX idx_products_tenant_name ON products(tenant_id, name);

CREATE TABLE partners_v4 (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    kind TEXT NOT NULL CHECK (kind IN ('customer', 'supplier')),
    code TEXT NOT NULL,
    name TEXT NOT NULL,
    contact_name TEXT,
    phone TEXT,
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    category_id TEXT,
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, kind, code),
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, category_id) REFERENCES partner_categories(tenant_id, id)
);
INSERT INTO partners_v4 (
    id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at
) SELECT id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at
FROM partners;
DROP TABLE partners;
ALTER TABLE partners_v4 RENAME TO partners;
CREATE INDEX idx_partners_tenant_kind_name ON partners(tenant_id, kind, name);

CREATE TABLE warehouses_v4 (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    code TEXT NOT NULL,
    name TEXT NOT NULL,
    address TEXT,
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    category_id TEXT,
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, code),
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, category_id) REFERENCES warehouse_categories(tenant_id, id)
);
INSERT INTO warehouses_v4 (
    id, tenant_id, code, name, address, active, created_at, updated_at
) SELECT id, tenant_id, code, name, address, active, created_at, updated_at
FROM warehouses;
DROP TABLE warehouses;
ALTER TABLE warehouses_v4 RENAME TO warehouses;
CREATE INDEX idx_warehouses_tenant_name ON warehouses(tenant_id, name);

PRAGMA defer_foreign_keys = OFF;
CREATE INDEX idx_products_category ON products(tenant_id, category_id);
CREATE INDEX idx_partners_category ON partners(tenant_id, category_id);
CREATE INDEX idx_warehouses_category ON warehouses(tenant_id, category_id);

CREATE TRIGGER trg_product_name_history_no_update BEFORE UPDATE ON product_name_history
BEGIN SELECT RAISE(ABORT, 'name history is immutable'); END;
CREATE TRIGGER trg_product_name_history_no_delete BEFORE DELETE ON product_name_history
BEGIN SELECT RAISE(ABORT, 'name history is immutable'); END;
CREATE TRIGGER trg_partner_name_history_no_update BEFORE UPDATE ON partner_name_history
BEGIN SELECT RAISE(ABORT, 'name history is immutable'); END;
CREATE TRIGGER trg_partner_name_history_no_delete BEFORE DELETE ON partner_name_history
BEGIN SELECT RAISE(ABORT, 'name history is immutable'); END;
CREATE TRIGGER trg_warehouse_name_history_no_update BEFORE UPDATE ON warehouse_name_history
BEGIN SELECT RAISE(ABORT, 'name history is immutable'); END;
CREATE TRIGGER trg_warehouse_name_history_no_delete BEFORE DELETE ON warehouse_name_history
BEGIN SELECT RAISE(ABORT, 'name history is immutable'); END;
