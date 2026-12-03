CREATE TABLE product_aliases_new (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    alias_type TEXT NOT NULL DEFAULT 'name' CHECK (alias_type = 'name'),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    sort_order INTEGER NOT NULL CHECK (sort_order > 0),
    source TEXT NOT NULL DEFAULT 'manual' CHECK (source IN ('manual', 'rename')),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    historical_changed_at TEXT,
    changed_by TEXT REFERENCES users(id),
    reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (tenant_id, owner_id, alias_type, sort_order),
    CHECK (source = 'manual' OR (active = 1 AND historical_changed_at IS NOT NULL)),
    FOREIGN KEY (tenant_id, owner_id) REFERENCES products(tenant_id, id)
);
INSERT INTO product_aliases_new (
    id, tenant_id, owner_id, alias_type, name, sort_order, source, active,
    historical_changed_at, changed_by, reason, created_at, updated_at
)
SELECT id, tenant_id, owner_id, 'name', name, sort_order, source, active,
       historical_changed_at, changed_by, reason, created_at, updated_at
FROM product_aliases;
DROP TABLE product_aliases;
ALTER TABLE product_aliases_new RENAME TO product_aliases;
CREATE UNIQUE INDEX product_aliases_manual_name_unique
    ON product_aliases (tenant_id, owner_id, alias_type, name) WHERE source = 'manual';
CREATE INDEX idx_product_aliases_owner
    ON product_aliases (tenant_id, owner_id, alias_type, sort_order);

CREATE TABLE warehouse_aliases_new (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    alias_type TEXT NOT NULL DEFAULT 'name' CHECK (alias_type = 'name'),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    sort_order INTEGER NOT NULL CHECK (sort_order > 0),
    source TEXT NOT NULL DEFAULT 'manual' CHECK (source IN ('manual', 'rename')),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    historical_changed_at TEXT,
    changed_by TEXT REFERENCES users(id),
    reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (tenant_id, owner_id, alias_type, sort_order),
    CHECK (source = 'manual' OR (active = 1 AND historical_changed_at IS NOT NULL)),
    FOREIGN KEY (tenant_id, owner_id) REFERENCES warehouses(tenant_id, id)
);
INSERT INTO warehouse_aliases_new (
    id, tenant_id, owner_id, alias_type, name, sort_order, source, active,
    historical_changed_at, changed_by, reason, created_at, updated_at
)
SELECT id, tenant_id, owner_id, 'name', name, sort_order, source, active,
       historical_changed_at, changed_by, reason, created_at, updated_at
FROM warehouse_aliases;
DROP TABLE warehouse_aliases;
ALTER TABLE warehouse_aliases_new RENAME TO warehouse_aliases;
CREATE UNIQUE INDEX warehouse_aliases_manual_name_unique
    ON warehouse_aliases (tenant_id, owner_id, alias_type, name) WHERE source = 'manual';
CREATE INDEX idx_warehouse_aliases_owner
    ON warehouse_aliases (tenant_id, owner_id, alias_type, sort_order);

CREATE TABLE partner_aliases_new (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    alias_type TEXT NOT NULL DEFAULT 'name' CHECK (alias_type IN ('name', 'code')),
    name TEXT NOT NULL CHECK (
        (alias_type = 'name' AND length(name) BETWEEN 1 AND 200)
        OR (alias_type = 'code' AND length(name) BETWEEN 1 AND 64)
    ),
    sort_order INTEGER NOT NULL CHECK (sort_order > 0),
    source TEXT NOT NULL DEFAULT 'manual' CHECK (source IN ('manual', 'rename')),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    historical_changed_at TEXT,
    changed_by TEXT REFERENCES users(id),
    reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (tenant_id, owner_id, alias_type, sort_order),
    CHECK (alias_type = 'code' OR source = 'manual' OR (active = 1 AND historical_changed_at IS NOT NULL)),
    FOREIGN KEY (tenant_id, owner_id) REFERENCES partners(tenant_id, id)
);
INSERT INTO partner_aliases_new (
    id, tenant_id, owner_id, alias_type, name, sort_order, source, active,
    historical_changed_at, changed_by, reason, created_at, updated_at
)
SELECT id, tenant_id, owner_id, 'name', name, sort_order, source, active,
       historical_changed_at, changed_by, reason, created_at, updated_at
FROM partner_aliases;
DROP TABLE partner_aliases;
ALTER TABLE partner_aliases_new RENAME TO partner_aliases;
CREATE UNIQUE INDEX partner_aliases_manual_name_unique
    ON partner_aliases (tenant_id, owner_id, alias_type, name) WHERE source = 'manual';
CREATE INDEX idx_partner_aliases_owner
    ON partner_aliases (tenant_id, owner_id, alias_type, sort_order);

CREATE TRIGGER product_aliases_rename_no_update
BEFORE UPDATE ON product_aliases WHEN OLD.source = 'rename'
BEGIN SELECT RAISE(ABORT, 'rename aliases are immutable'); END;
CREATE TRIGGER product_aliases_rename_no_delete
BEFORE DELETE ON product_aliases WHEN OLD.source = 'rename'
BEGIN SELECT RAISE(ABORT, 'rename aliases are immutable'); END;
CREATE TRIGGER warehouse_aliases_rename_no_update
BEFORE UPDATE ON warehouse_aliases WHEN OLD.source = 'rename'
BEGIN SELECT RAISE(ABORT, 'rename aliases are immutable'); END;
CREATE TRIGGER warehouse_aliases_rename_no_delete
BEFORE DELETE ON warehouse_aliases WHEN OLD.source = 'rename'
BEGIN SELECT RAISE(ABORT, 'rename aliases are immutable'); END;
CREATE TRIGGER partner_aliases_rename_no_update
BEFORE UPDATE ON partner_aliases WHEN OLD.source = 'rename'
BEGIN SELECT RAISE(ABORT, 'rename aliases are immutable'); END;
CREATE TRIGGER partner_aliases_rename_no_delete
BEFORE DELETE ON partner_aliases WHEN OLD.source = 'rename'
BEGIN SELECT RAISE(ABORT, 'rename aliases are immutable'); END;
