-- Task 14 custom attributes: typed definitions with version, period, status and tenant-scoped values.
CREATE TABLE attribute_definition (
    id             TEXT PRIMARY KEY,
    tenant_id      TEXT NOT NULL REFERENCES tenants(id),
    code           TEXT NOT NULL CHECK (length(trim(code)) BETWEEN 1 AND 64),
    name           TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 128),
    value_type     TEXT NOT NULL CHECK (value_type IN ('text','integer','decimal','boolean','date')),
    version        TEXT NOT NULL CHECK (length(trim(version)) BETWEEN 1 AND 32),
    status         TEXT NOT NULL DEFAULT 'draft'
                   CHECK (status IN ('draft','active','disabled')),
    effective_from TEXT NOT NULL,
    effective_to   TEXT,
    max_length     INTEGER CHECK (max_length IS NULL OR max_length BETWEEN 1 AND 1000),
    options_json   TEXT NOT NULL DEFAULT '[]',
    industry_code  TEXT CHECK (industry_code IS NULL OR length(trim(industry_code)) BETWEEN 1 AND 32),
    remark         TEXT CHECK (remark IS NULL OR length(trim(remark)) <= 500),
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL,
    CONSTRAINT uq_attribute_definition_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_attribute_definition_version UNIQUE (tenant_id, code, version),
    CONSTRAINT ck_attribute_definition_period CHECK (
        effective_to IS NULL OR effective_to >= effective_from
    ),
    CONSTRAINT ck_attribute_definition_length CHECK (
        max_length IS NULL OR value_type = 'text'
    )
);

CREATE UNIQUE INDEX uq_attribute_definition_active
    ON attribute_definition(tenant_id, code) WHERE status = 'active';

CREATE TABLE goods_attribute_value (
    id             TEXT PRIMARY KEY,
    tenant_id      TEXT NOT NULL REFERENCES tenants(id),
    goods_id       TEXT NOT NULL,
    definition_id  TEXT NOT NULL,
    value          TEXT NOT NULL CHECK (length(trim(value)) BETWEEN 1 AND 1000),
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL,
    CONSTRAINT uq_goods_attribute_value_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_goods_attribute_value_target UNIQUE (tenant_id, goods_id, definition_id),
    FOREIGN KEY (tenant_id, goods_id) REFERENCES goods(tenant_id, id),
    FOREIGN KEY (tenant_id, definition_id) REFERENCES attribute_definition(tenant_id, id)
);

CREATE INDEX idx_goods_attribute_value_goods ON goods_attribute_value(tenant_id, goods_id);
