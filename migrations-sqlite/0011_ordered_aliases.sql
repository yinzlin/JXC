CREATE TABLE product_aliases_new (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    sort_order INTEGER NOT NULL CHECK (sort_order > 0),
    source TEXT NOT NULL DEFAULT 'manual' CHECK (source IN ('manual', 'rename')),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    historical_changed_at TEXT,
    changed_by TEXT REFERENCES users(id),
    reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (tenant_id, owner_id, sort_order),
    CHECK (source = 'manual' OR (active = 1 AND historical_changed_at IS NOT NULL)),
    FOREIGN KEY (tenant_id, owner_id) REFERENCES products(tenant_id, id)
);
INSERT INTO product_aliases_new (
    id, tenant_id, owner_id, name, sort_order, source, active,
    historical_changed_at, changed_by, reason, created_at, updated_at
)
SELECT id, tenant_id, owner_id, name,
       ROW_NUMBER() OVER (PARTITION BY tenant_id, owner_id ORDER BY created_at, id),
       'manual', active, NULL, NULL, NULL, created_at, updated_at
FROM product_aliases;
INSERT INTO product_aliases_new (
    id, tenant_id, owner_id, name, sort_order, source, active,
    historical_changed_at, changed_by, reason, created_at, updated_at
)
SELECT h.id, h.tenant_id, h.owner_id, h.old_name,
       COALESCE(existing.max_order, 0) + ROW_NUMBER() OVER (
           PARTITION BY h.tenant_id, h.owner_id ORDER BY h.changed_at, h.id
       ),
       'rename', 1, h.changed_at, h.changed_by, h.reason, h.changed_at, h.changed_at
FROM product_name_history h
LEFT JOIN (
    SELECT tenant_id, owner_id, MAX(sort_order) AS max_order
    FROM product_aliases_new GROUP BY tenant_id, owner_id
) existing ON existing.tenant_id = h.tenant_id AND existing.owner_id = h.owner_id;
DROP TABLE product_aliases;
ALTER TABLE product_aliases_new RENAME TO product_aliases;
CREATE UNIQUE INDEX product_aliases_manual_name_unique
    ON product_aliases (tenant_id, owner_id, name) WHERE source = 'manual';
CREATE INDEX idx_product_aliases_owner
    ON product_aliases (tenant_id, owner_id, sort_order);

CREATE TABLE partner_aliases_new (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    sort_order INTEGER NOT NULL CHECK (sort_order > 0),
    source TEXT NOT NULL DEFAULT 'manual' CHECK (source IN ('manual', 'rename')),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    historical_changed_at TEXT,
    changed_by TEXT REFERENCES users(id),
    reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (tenant_id, owner_id, sort_order),
    CHECK (source = 'manual' OR (active = 1 AND historical_changed_at IS NOT NULL)),
    FOREIGN KEY (tenant_id, owner_id) REFERENCES partners(tenant_id, id)
);
INSERT INTO partner_aliases_new (
    id, tenant_id, owner_id, name, sort_order, source, active,
    historical_changed_at, changed_by, reason, created_at, updated_at
)
SELECT id, tenant_id, owner_id, name,
       ROW_NUMBER() OVER (PARTITION BY tenant_id, owner_id ORDER BY created_at, id),
       'manual', active, NULL, NULL, NULL, created_at, updated_at
FROM partner_aliases;
INSERT INTO partner_aliases_new (
    id, tenant_id, owner_id, name, sort_order, source, active,
    historical_changed_at, changed_by, reason, created_at, updated_at
)
SELECT h.id, h.tenant_id, h.owner_id, h.old_name,
       COALESCE(existing.max_order, 0) + ROW_NUMBER() OVER (
           PARTITION BY h.tenant_id, h.owner_id ORDER BY h.changed_at, h.id
       ),
       'rename', 1, h.changed_at, h.changed_by, h.reason, h.changed_at, h.changed_at
FROM partner_name_history h
LEFT JOIN (
    SELECT tenant_id, owner_id, MAX(sort_order) AS max_order
    FROM partner_aliases_new GROUP BY tenant_id, owner_id
) existing ON existing.tenant_id = h.tenant_id AND existing.owner_id = h.owner_id;
DROP TABLE partner_aliases;
ALTER TABLE partner_aliases_new RENAME TO partner_aliases;
CREATE UNIQUE INDEX partner_aliases_manual_name_unique
    ON partner_aliases (tenant_id, owner_id, name) WHERE source = 'manual';
CREATE INDEX idx_partner_aliases_owner
    ON partner_aliases (tenant_id, owner_id, sort_order);

CREATE TABLE warehouse_aliases_new (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    sort_order INTEGER NOT NULL CHECK (sort_order > 0),
    source TEXT NOT NULL DEFAULT 'manual' CHECK (source IN ('manual', 'rename')),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    historical_changed_at TEXT,
    changed_by TEXT REFERENCES users(id),
    reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (tenant_id, owner_id, sort_order),
    CHECK (source = 'manual' OR (active = 1 AND historical_changed_at IS NOT NULL)),
    FOREIGN KEY (tenant_id, owner_id) REFERENCES warehouses(tenant_id, id)
);
INSERT INTO warehouse_aliases_new (
    id, tenant_id, owner_id, name, sort_order, source, active,
    historical_changed_at, changed_by, reason, created_at, updated_at
)
SELECT id, tenant_id, owner_id, name,
       ROW_NUMBER() OVER (PARTITION BY tenant_id, owner_id ORDER BY created_at, id),
       'manual', active, NULL, NULL, NULL, created_at, updated_at
FROM warehouse_aliases;
INSERT INTO warehouse_aliases_new (
    id, tenant_id, owner_id, name, sort_order, source, active,
    historical_changed_at, changed_by, reason, created_at, updated_at
)
SELECT h.id, h.tenant_id, h.owner_id, h.old_name,
       COALESCE(existing.max_order, 0) + ROW_NUMBER() OVER (
           PARTITION BY h.tenant_id, h.owner_id ORDER BY h.changed_at, h.id
       ),
       'rename', 1, h.changed_at, h.changed_by, h.reason, h.changed_at, h.changed_at
FROM warehouse_name_history h
LEFT JOIN (
    SELECT tenant_id, owner_id, MAX(sort_order) AS max_order
    FROM warehouse_aliases_new GROUP BY tenant_id, owner_id
) existing ON existing.tenant_id = h.tenant_id AND existing.owner_id = h.owner_id;
DROP TABLE warehouse_aliases;
ALTER TABLE warehouse_aliases_new RENAME TO warehouse_aliases;
CREATE UNIQUE INDEX warehouse_aliases_manual_name_unique
    ON warehouse_aliases (tenant_id, owner_id, name) WHERE source = 'manual';
CREATE INDEX idx_warehouse_aliases_owner
    ON warehouse_aliases (tenant_id, owner_id, sort_order);

CREATE TABLE name_display_preferences (
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('product', 'partner', 'warehouse')),
    owner_id TEXT NOT NULL,
    alias_id TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    PRIMARY KEY (tenant_id, owner_kind, owner_id)
);
CREATE INDEX name_display_preferences_alias
    ON name_display_preferences (tenant_id, alias_id);

CREATE TRIGGER product_aliases_rename_no_update
BEFORE UPDATE ON product_aliases WHEN OLD.source = 'rename'
BEGIN SELECT RAISE(ABORT, 'rename aliases are immutable'); END;
CREATE TRIGGER product_aliases_rename_no_delete
BEFORE DELETE ON product_aliases WHEN OLD.source = 'rename'
BEGIN SELECT RAISE(ABORT, 'rename aliases are immutable'); END;
CREATE TRIGGER partner_aliases_rename_no_update
BEFORE UPDATE ON partner_aliases WHEN OLD.source = 'rename'
BEGIN SELECT RAISE(ABORT, 'rename aliases are immutable'); END;
CREATE TRIGGER partner_aliases_rename_no_delete
BEFORE DELETE ON partner_aliases WHEN OLD.source = 'rename'
BEGIN SELECT RAISE(ABORT, 'rename aliases are immutable'); END;
CREATE TRIGGER warehouse_aliases_rename_no_update
BEFORE UPDATE ON warehouse_aliases WHEN OLD.source = 'rename'
BEGIN SELECT RAISE(ABORT, 'rename aliases are immutable'); END;
CREATE TRIGGER warehouse_aliases_rename_no_delete
BEFORE DELETE ON warehouse_aliases WHEN OLD.source = 'rename'
BEGIN SELECT RAISE(ABORT, 'rename aliases are immutable'); END;

DROP TABLE product_name_history;
DROP TABLE partner_name_history;
DROP TABLE warehouse_name_history;
