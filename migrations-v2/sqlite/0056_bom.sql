-- Task 14 BOM: parent and material both reference goods; versions and defaults are tenant-scoped.
CREATE TABLE bom (
    id             TEXT PRIMARY KEY,
    tenant_id      TEXT NOT NULL REFERENCES tenants(id),
    goods_id       TEXT NOT NULL,
    version        TEXT NOT NULL CHECK (length(trim(version)) BETWEEN 1 AND 32),
    is_default     INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    is_enabled     INTEGER NOT NULL DEFAULT 1 CHECK (is_enabled IN (0, 1)),
    effective_from TEXT NOT NULL,
    effective_to   TEXT,
    remark         TEXT CHECK (remark IS NULL OR length(trim(remark)) <= 500),
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL,
    CONSTRAINT uq_bom_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_bom_version UNIQUE (tenant_id, goods_id, version),
    CONSTRAINT ck_bom_period CHECK (effective_to IS NULL OR effective_to >= effective_from),
    CONSTRAINT ck_bom_default_enabled CHECK (is_default = 0 OR is_enabled = 1),
    FOREIGN KEY (tenant_id, goods_id) REFERENCES goods(tenant_id, id)
);

CREATE UNIQUE INDEX uq_bom_default_version
    ON bom(tenant_id, goods_id) WHERE is_default = 1;

CREATE TABLE bom_item (
    id                TEXT PRIMARY KEY,
    tenant_id         TEXT NOT NULL REFERENCES tenants(id),
    bom_id            TEXT NOT NULL REFERENCES bom(id) ON DELETE CASCADE,
    material_goods_id TEXT NOT NULL,
    quantity          TEXT NOT NULL CHECK (CAST(quantity AS REAL) > 0),
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    CONSTRAINT uq_bom_item_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_bom_item_material UNIQUE (tenant_id, bom_id, material_goods_id),
    FOREIGN KEY (tenant_id, bom_id) REFERENCES bom(tenant_id, id),
    FOREIGN KEY (tenant_id, material_goods_id) REFERENCES goods(tenant_id, id)
);

CREATE INDEX idx_bom_items_bom ON bom_item(tenant_id, bom_id);
