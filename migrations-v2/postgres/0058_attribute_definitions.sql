-- Task 14 custom attributes: typed definitions with version, period, status and tenant-scoped values.
CREATE TABLE attribute_definition (
    id             UUID PRIMARY KEY,
    tenant_id      UUID NOT NULL REFERENCES tenants(id),
    code           VARCHAR(64) NOT NULL CHECK (char_length(btrim(code)) BETWEEN 1 AND 64),
    name           VARCHAR(128) NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 128),
    value_type     VARCHAR(16) NOT NULL CHECK (value_type IN ('text','integer','decimal','boolean','date')),
    version        VARCHAR(32) NOT NULL CHECK (char_length(btrim(version)) BETWEEN 1 AND 32),
    status         VARCHAR(16) NOT NULL DEFAULT 'draft'
                   CHECK (status IN ('draft','active','disabled')),
    effective_from TIMESTAMPTZ NOT NULL,
    effective_to   TIMESTAMPTZ,
    max_length     INTEGER CHECK (max_length IS NULL OR max_length BETWEEN 1 AND 1000),
    options_json   JSONB NOT NULL DEFAULT '[]'::jsonb,
    industry_code  VARCHAR(32) CHECK (industry_code IS NULL OR char_length(btrim(industry_code)) BETWEEN 1 AND 32),
    remark         VARCHAR(500) CHECK (remark IS NULL OR char_length(btrim(remark)) <= 500),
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
    id             UUID PRIMARY KEY,
    tenant_id      UUID NOT NULL REFERENCES tenants(id),
    goods_id       UUID NOT NULL,
    definition_id  UUID NOT NULL,
    value          VARCHAR(1000) NOT NULL CHECK (char_length(btrim(value)) BETWEEN 1 AND 1000),
    created_at     TIMESTAMPTZ NOT NULL,
    updated_at     TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_goods_attribute_value_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_goods_attribute_value_target UNIQUE (tenant_id, goods_id, definition_id),
    FOREIGN KEY (tenant_id, goods_id) REFERENCES goods(tenant_id, id),
    FOREIGN KEY (tenant_id, definition_id) REFERENCES attribute_definition(tenant_id, id)
);

CREATE INDEX idx_goods_attribute_value_goods ON goods_attribute_value(tenant_id, goods_id);
