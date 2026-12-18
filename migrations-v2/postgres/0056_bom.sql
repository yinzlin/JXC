-- Task 14 BOM: parent and material both reference goods; versions and defaults are tenant-scoped.
CREATE TABLE bom (
    id             UUID PRIMARY KEY,
    tenant_id      UUID NOT NULL REFERENCES tenants(id),
    goods_id       UUID NOT NULL,
    version        VARCHAR(32) NOT NULL CHECK (char_length(btrim(version)) BETWEEN 1 AND 32),
    is_default     BOOLEAN NOT NULL DEFAULT FALSE,
    is_enabled     BOOLEAN NOT NULL DEFAULT TRUE,
    effective_from TIMESTAMPTZ NOT NULL,
    effective_to   TIMESTAMPTZ,
    remark         VARCHAR(500) CHECK (remark IS NULL OR char_length(btrim(remark)) <= 500),
    created_at     TIMESTAMPTZ NOT NULL,
    updated_at     TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_bom_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_bom_version UNIQUE (tenant_id, goods_id, version),
    CONSTRAINT ck_bom_period CHECK (effective_to IS NULL OR effective_to >= effective_from),
    CONSTRAINT ck_bom_default_enabled CHECK (NOT is_default OR is_enabled),
    FOREIGN KEY (tenant_id, goods_id) REFERENCES goods(tenant_id, id)
);

CREATE UNIQUE INDEX uq_bom_default_version
    ON bom(tenant_id, goods_id) WHERE is_default;

CREATE TABLE bom_item (
    id                UUID PRIMARY KEY,
    tenant_id         UUID NOT NULL REFERENCES tenants(id),
    bom_id            UUID NOT NULL REFERENCES bom(id) ON DELETE CASCADE,
    material_goods_id UUID NOT NULL,
    quantity          NUMERIC(18, 6) NOT NULL CHECK (quantity > 0),
    created_at        TIMESTAMPTZ NOT NULL,
    updated_at        TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_bom_item_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_bom_item_material UNIQUE (tenant_id, bom_id, material_goods_id),
    FOREIGN KEY (tenant_id, bom_id) REFERENCES bom(tenant_id, id),
    FOREIGN KEY (tenant_id, material_goods_id) REFERENCES goods(tenant_id, id)
);

CREATE INDEX idx_bom_items_bom ON bom_item(tenant_id, bom_id);
