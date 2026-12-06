-- 新旧模型并存阶段的物料/SKU 主数据与仓库授权。
-- SQLite 的价格、库存、税率、换算率和置信度均以整数定点存储：
-- 价格/税率/换算率为六位小数，库存为四位小数，confidence 为万分之一。

CREATE TABLE units (
    id          TEXT PRIMARY KEY,
    tenant_id   TEXT NOT NULL REFERENCES tenants(id),
    code        TEXT CHECK (code IS NULL OR length(trim(code)) BETWEEN 1 AND 64),
    name        TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 100),
    active      INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at  TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at  TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    CONSTRAINT uq_units_tenant_code UNIQUE (tenant_id, code),
    CONSTRAINT uq_units_tenant_id UNIQUE (tenant_id, id)
);

CREATE INDEX idx_units_tenant_name ON units(tenant_id, name);

CREATE TABLE goods (
    id                      TEXT PRIMARY KEY,
    tenant_id               TEXT NOT NULL REFERENCES tenants(id),
    category_id             TEXT,
    goods_code              TEXT NOT NULL CHECK (length(trim(goods_code)) BETWEEN 1 AND 64),
    name                    TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
    spec_base               TEXT CHECK (spec_base IS NULL OR length(spec_base) <= 1000),
    image_url               TEXT CHECK (image_url IS NULL OR length(image_url) <= 4000000),
    base_unit_id            TEXT,
    track_batch             INTEGER NOT NULL DEFAULT 0 CHECK (track_batch IN (0, 1)),
    track_expiry            INTEGER NOT NULL DEFAULT 0 CHECK (track_expiry IN (0, 1)),
    track_serial            INTEGER NOT NULL DEFAULT 0 CHECK (track_serial IN (0, 1)),
    is_service              INTEGER NOT NULL DEFAULT 0 CHECK (is_service IN (0, 1)),
    is_bom_root             INTEGER NOT NULL DEFAULT 0 CHECK (is_bom_root IN (0, 1)),
    purchase_allowed        INTEGER NOT NULL DEFAULT 1 CHECK (purchase_allowed IN (0, 1)),
    sales_allowed           INTEGER NOT NULL DEFAULT 1 CHECK (sales_allowed IN (0, 1)),
    production_allowed      INTEGER NOT NULL DEFAULT 0 CHECK (production_allowed IN (0, 1)),
    production_consumable   INTEGER NOT NULL DEFAULT 0 CHECK (production_consumable IN (0, 1)),
    manufactured            INTEGER NOT NULL DEFAULT 0 CHECK (manufactured IN (0, 1)),
    track_inventory         INTEGER NOT NULL DEFAULT 1 CHECK (track_inventory IN (0, 1)),
    allow_negative_stock    INTEGER NOT NULL DEFAULT 0 CHECK (allow_negative_stock IN (0, 1)),
    reference_purchase_price INTEGER CHECK (
        reference_purchase_price IS NULL OR reference_purchase_price >= 0
    ),
    reference_sale_price    INTEGER CHECK (
        reference_sale_price IS NULL OR reference_sale_price >= 0
    ),
    minimum_stock           INTEGER CHECK (minimum_stock IS NULL OR minimum_stock >= 0),
    maximum_stock           INTEGER CHECK (maximum_stock IS NULL OR maximum_stock >= 0),
    tax_rate                INTEGER NOT NULL DEFAULT 0 CHECK (tax_rate BETWEEN 0 AND 1000000),
    note                    TEXT CHECK (note IS NULL OR length(note) <= 1000),
    active                  INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    merged_to_goods_id      TEXT,
    created_at              TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at              TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    CONSTRAINT uq_goods_tenant_code UNIQUE (tenant_id, goods_code),
    CONSTRAINT uq_goods_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT ck_goods_expire_needs_batch CHECK (track_expiry = 0 OR track_batch = 1),
    CONSTRAINT ck_goods_service_no_stock CHECK (is_service = 0 OR track_inventory = 0),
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
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL REFERENCES tenants(id),
    goods_id            TEXT NOT NULL,
    sku_code            TEXT NOT NULL CHECK (length(trim(sku_code)) BETWEEN 1 AND 64),
    package_spec        TEXT CHECK (package_spec IS NULL OR length(package_spec) <= 500),
    unit_id             TEXT,
    conversion_rate     INTEGER NOT NULL DEFAULT 1000000 CHECK (conversion_rate > 0),
    barcode             TEXT CHECK (barcode IS NULL OR length(barcode) BETWEEN 1 AND 128),
    is_enabled          INTEGER NOT NULL DEFAULT 1 CHECK (is_enabled IN (0, 1)),
    created_at          TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at          TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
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
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL REFERENCES tenants(id),
    sku_id              TEXT NOT NULL,
    name                TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 50),
    factor_to_base      INTEGER NOT NULL DEFAULT 1000000 CHECK (factor_to_base > 0),
    is_base             INTEGER NOT NULL DEFAULT 0 CHECK (is_base IN (0, 1)),
    active              INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at          TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at          TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    CONSTRAINT uq_sku_units_sku_name UNIQUE (tenant_id, sku_id, name),
    CONSTRAINT uq_sku_units_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT ck_sku_units_base_factor CHECK (
        is_base = 0 OR factor_to_base = 1000000
    ),
    CONSTRAINT ck_sku_units_base_active CHECK (is_base = 0 OR active = 1),
    CONSTRAINT fk_sku_units_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX uq_sku_units_one_base
    ON sku_units(tenant_id, sku_id) WHERE is_base = 1;
CREATE INDEX idx_sku_units_sku
    ON sku_units(tenant_id, sku_id, active, name);

CREATE TABLE sku_barcodes (
    id              TEXT PRIMARY KEY,
    tenant_id       TEXT NOT NULL REFERENCES tenants(id),
    sku_id          TEXT NOT NULL,
    code_type       TEXT NOT NULL CHECK (length(trim(code_type)) BETWEEN 1 AND 32),
    code_value      TEXT NOT NULL CHECK (length(trim(code_value)) BETWEEN 1 AND 128),
    is_primary      INTEGER NOT NULL DEFAULT 0 CHECK (is_primary IN (0, 1)),
    active          INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    valid_from      TEXT CHECK (valid_from IS NULL OR length(valid_from) = 10),
    valid_to        TEXT CHECK (valid_to IS NULL OR length(valid_to) = 10),
    created_at      TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at      TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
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
    WHERE is_primary = 1 AND active = 1;

CREATE TABLE external_entity_mapping (
    id              TEXT PRIMARY KEY,
    tenant_id       TEXT NOT NULL REFERENCES tenants(id),
    entity_type     TEXT NOT NULL CHECK (entity_type IN ('goods', 'sku', 'partner', 'warehouse')),
    source_system   TEXT NOT NULL CHECK (length(trim(source_system)) BETWEEN 1 AND 64),
    source_code     TEXT NOT NULL CHECK (length(trim(source_code)) BETWEEN 1 AND 128),
    target_id       TEXT NOT NULL,
    match_type      TEXT NOT NULL CHECK (match_type IN ('strong', 'scored', 'manual')),
    confidence      INTEGER NOT NULL DEFAULT 10000 CHECK (confidence BETWEEN 0 AND 10000),
    batch_id        TEXT,
    created_at      TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    CONSTRAINT uq_external_mapping_source
        UNIQUE (tenant_id, entity_type, source_system, source_code),
    CONSTRAINT uq_external_mapping_tenant_id UNIQUE (tenant_id, id)
);

CREATE INDEX idx_external_mapping_target
    ON external_entity_mapping(tenant_id, entity_type, target_id);
CREATE INDEX idx_external_mapping_batch
    ON external_entity_mapping(tenant_id, batch_id);

CREATE TABLE warehouse_scope (
    id              TEXT PRIMARY KEY,
    tenant_id       TEXT NOT NULL REFERENCES tenants(id),
    subject_type    TEXT NOT NULL CHECK (subject_type IN ('user', 'role')),
    subject_id      TEXT NOT NULL,
    warehouse_id    TEXT NOT NULL,
    can_read        INTEGER NOT NULL DEFAULT 1 CHECK (can_read IN (0, 1)),
    can_write       INTEGER NOT NULL DEFAULT 0 CHECK (can_write IN (0, 1)),
    created_at      TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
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
