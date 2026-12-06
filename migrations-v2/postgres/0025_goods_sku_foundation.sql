-- 新旧模型并存阶段的物料/SKU 主数据与仓库授权。
-- 金额、换算率、库存和置信度使用 NUMERIC；SQLite 对应值使用整数定点。

CREATE TABLE units (
    id          UUID PRIMARY KEY,
    tenant_id   UUID NOT NULL REFERENCES tenants(id),
    code        TEXT CHECK (code IS NULL OR length(btrim(code)) BETWEEN 1 AND 64),
    name        TEXT NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 100),
    active      BOOLEAN NOT NULL DEFAULT TRUE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_units_tenant_code UNIQUE (tenant_id, code),
    CONSTRAINT uq_units_tenant_id UNIQUE (tenant_id, id)
);

CREATE INDEX idx_units_tenant_name ON units(tenant_id, name);

CREATE TABLE goods (
    id                      UUID PRIMARY KEY,
    tenant_id               UUID NOT NULL REFERENCES tenants(id),
    category_id             UUID,
    goods_code              TEXT NOT NULL CHECK (length(btrim(goods_code)) BETWEEN 1 AND 64),
    name                    TEXT NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 200),
    spec_base               TEXT CHECK (spec_base IS NULL OR length(spec_base) <= 1000),
    image_url               TEXT CHECK (image_url IS NULL OR length(image_url) <= 4000000),
    base_unit_id            UUID,
    track_batch             BOOLEAN NOT NULL DEFAULT FALSE,
    track_expiry            BOOLEAN NOT NULL DEFAULT FALSE,
    track_serial            BOOLEAN NOT NULL DEFAULT FALSE,
    is_service              BOOLEAN NOT NULL DEFAULT FALSE,
    is_bom_root             BOOLEAN NOT NULL DEFAULT FALSE,
    purchase_allowed        BOOLEAN NOT NULL DEFAULT TRUE,
    sales_allowed           BOOLEAN NOT NULL DEFAULT TRUE,
    production_allowed      BOOLEAN NOT NULL DEFAULT FALSE,
    production_consumable   BOOLEAN NOT NULL DEFAULT FALSE,
    manufactured            BOOLEAN NOT NULL DEFAULT FALSE,
    track_inventory         BOOLEAN NOT NULL DEFAULT TRUE,
    allow_negative_stock    BOOLEAN NOT NULL DEFAULT FALSE,
    reference_purchase_price NUMERIC(18, 6) CHECK (
        reference_purchase_price IS NULL OR reference_purchase_price >= 0
    ),
    reference_sale_price    NUMERIC(18, 6) CHECK (
        reference_sale_price IS NULL OR reference_sale_price >= 0
    ),
    minimum_stock           NUMERIC(18, 4) CHECK (minimum_stock IS NULL OR minimum_stock >= 0),
    maximum_stock           NUMERIC(18, 4) CHECK (maximum_stock IS NULL OR maximum_stock >= 0),
    tax_rate                NUMERIC(9, 6) NOT NULL DEFAULT 0 CHECK (tax_rate BETWEEN 0 AND 1),
    note                    TEXT CHECK (note IS NULL OR length(note) <= 1000),
    active                  BOOLEAN NOT NULL DEFAULT TRUE,
    merged_to_goods_id      UUID,
    created_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_goods_tenant_code UNIQUE (tenant_id, goods_code),
    CONSTRAINT uq_goods_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT ck_goods_expire_needs_batch CHECK (NOT track_expiry OR track_batch),
    CONSTRAINT ck_goods_service_no_stock CHECK (NOT is_service OR NOT track_inventory),
    CONSTRAINT ck_goods_merge_not_self CHECK (
        merged_to_goods_id IS NULL OR merged_to_goods_id <> id
    ),
    CONSTRAINT ck_goods_stock_range CHECK (
        minimum_stock IS NULL OR maximum_stock IS NULL OR minimum_stock <= maximum_stock
    ),
    CONSTRAINT fk_goods_category FOREIGN KEY (tenant_id, category_id)
        REFERENCES product_categories(tenant_id, id),
    CONSTRAINT fk_goods_base_unit FOREIGN KEY (tenant_id, base_unit_id)
        REFERENCES units(tenant_id, id),
    CONSTRAINT fk_goods_merge_target FOREIGN KEY (tenant_id, merged_to_goods_id)
        REFERENCES goods(tenant_id, id)
);

CREATE INDEX idx_goods_tenant_name ON goods(tenant_id, name);
CREATE INDEX idx_goods_category ON goods(tenant_id, category_id);
CREATE INDEX idx_goods_merge_target ON goods(tenant_id, merged_to_goods_id);

CREATE TABLE skus (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id),
    goods_id            UUID NOT NULL,
    sku_code            TEXT NOT NULL CHECK (length(btrim(sku_code)) BETWEEN 1 AND 64),
    package_spec        TEXT CHECK (package_spec IS NULL OR length(package_spec) <= 500),
    unit_id             UUID,
    conversion_rate     NUMERIC(18, 6) NOT NULL DEFAULT 1 CHECK (conversion_rate > 0),
    barcode             TEXT CHECK (barcode IS NULL OR length(barcode) BETWEEN 1 AND 128),
    is_enabled          BOOLEAN NOT NULL DEFAULT TRUE,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_skus_tenant_code UNIQUE (tenant_id, sku_code),
    CONSTRAINT uq_skus_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT fk_skus_goods FOREIGN KEY (tenant_id, goods_id)
        REFERENCES goods(tenant_id, id),
    CONSTRAINT fk_skus_unit FOREIGN KEY (tenant_id, unit_id)
        REFERENCES units(tenant_id, id)
);

CREATE INDEX idx_skus_goods ON skus(tenant_id, goods_id, is_enabled);
CREATE INDEX idx_skus_barcode ON skus(tenant_id, barcode);

CREATE TABLE sku_units (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id),
    sku_id              UUID NOT NULL,
    name                TEXT NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 50),
    factor_to_base      NUMERIC(18, 6) NOT NULL DEFAULT 1 CHECK (factor_to_base > 0),
    is_base             BOOLEAN NOT NULL DEFAULT FALSE,
    active              BOOLEAN NOT NULL DEFAULT TRUE,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_sku_units_sku_name UNIQUE (tenant_id, sku_id, name),
    CONSTRAINT uq_sku_units_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT ck_sku_units_base_factor CHECK (NOT is_base OR factor_to_base = 1),
    CONSTRAINT ck_sku_units_base_active CHECK (NOT is_base OR active),
    CONSTRAINT fk_sku_units_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX uq_sku_units_one_base
    ON sku_units(tenant_id, sku_id) WHERE is_base;
CREATE INDEX idx_sku_units_sku
    ON sku_units(tenant_id, sku_id, active, name);

CREATE TABLE sku_barcodes (
    id              UUID PRIMARY KEY,
    tenant_id       UUID NOT NULL REFERENCES tenants(id),
    sku_id          UUID NOT NULL,
    code_type       TEXT NOT NULL CHECK (length(btrim(code_type)) BETWEEN 1 AND 32),
    code_value      TEXT NOT NULL CHECK (length(btrim(code_value)) BETWEEN 1 AND 128),
    is_primary      BOOLEAN NOT NULL DEFAULT FALSE,
    active          BOOLEAN NOT NULL DEFAULT TRUE,
    valid_from      DATE,
    valid_to        DATE,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_sku_barcodes_tenant_type_value
        UNIQUE (tenant_id, code_type, code_value),
    CONSTRAINT uq_sku_barcodes_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT ck_sku_barcodes_valid_range CHECK (
        valid_from IS NULL OR valid_to IS NULL OR valid_from <= valid_to
    ),
    CONSTRAINT fk_sku_barcodes_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX idx_sku_barcodes_sku
    ON sku_barcodes(tenant_id, sku_id, active);
CREATE INDEX idx_sku_barcodes_value
    ON sku_barcodes(tenant_id, code_value);
CREATE UNIQUE INDEX uq_sku_barcodes_primary
    ON sku_barcodes(tenant_id, sku_id)
    WHERE is_primary AND active;

CREATE TABLE external_entity_mapping (
    id              UUID PRIMARY KEY,
    tenant_id       UUID NOT NULL REFERENCES tenants(id),
    entity_type     TEXT NOT NULL CHECK (entity_type IN ('goods', 'sku', 'partner', 'warehouse')),
    source_system   TEXT NOT NULL CHECK (length(btrim(source_system)) BETWEEN 1 AND 64),
    source_code     TEXT NOT NULL CHECK (length(btrim(source_code)) BETWEEN 1 AND 128),
    target_id       UUID NOT NULL,
    match_type      TEXT NOT NULL CHECK (match_type IN ('strong', 'scored', 'manual')),
    confidence      NUMERIC(6, 4) NOT NULL DEFAULT 1 CHECK (confidence BETWEEN 0 AND 1),
    batch_id        UUID,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_external_mapping_source
        UNIQUE (tenant_id, entity_type, source_system, source_code),
    CONSTRAINT uq_external_mapping_tenant_id UNIQUE (tenant_id, id)
);

CREATE INDEX idx_external_mapping_target
    ON external_entity_mapping(tenant_id, entity_type, target_id);
CREATE INDEX idx_external_mapping_batch
    ON external_entity_mapping(tenant_id, batch_id);

CREATE TABLE warehouse_scope (
    id              UUID PRIMARY KEY,
    tenant_id       UUID NOT NULL REFERENCES tenants(id),
    subject_type    TEXT NOT NULL CHECK (subject_type IN ('user', 'role')),
    subject_id      UUID NOT NULL,
    warehouse_id    UUID NOT NULL,
    can_read        BOOLEAN NOT NULL DEFAULT TRUE,
    can_write       BOOLEAN NOT NULL DEFAULT FALSE,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_warehouse_scope_subject_warehouse
        UNIQUE (tenant_id, subject_type, subject_id, warehouse_id),
    CONSTRAINT uq_warehouse_scope_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT fk_warehouse_scope_warehouse FOREIGN KEY (tenant_id, warehouse_id)
        REFERENCES warehouses(tenant_id, id)
);

CREATE INDEX idx_warehouse_scope_subject
    ON warehouse_scope(tenant_id, subject_type, subject_id);
CREATE INDEX idx_warehouse_scope_warehouse
    ON warehouse_scope(tenant_id, warehouse_id);

-- users 缺少 (tenant_id, id) 唯一键，且当前没有角色表；
-- 因此 subject_id 不做用户/角色外键，仅对仓库建立租户复合外键。
