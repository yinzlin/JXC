-- Phase 3: 多门店电子秤设备与商品 PLU 映射。
CREATE TABLE scale_devices (
    id                     TEXT PRIMARY KEY,
    tenant_id              TEXT NOT NULL REFERENCES tenants(id),
    warehouse_id           TEXT REFERENCES warehouses(id),
    code                   TEXT NOT NULL,
    name                   TEXT NOT NULL,
    barcode_prefix         TEXT NOT NULL DEFAULT '',
    plu_length             INTEGER NOT NULL CHECK (plu_length BETWEEN 1 AND 8),
    value_kind             TEXT NOT NULL CHECK (value_kind IN ('weight', 'price')),
    value_digits           INTEGER NOT NULL CHECK (value_digits BETWEEN 1 AND 8),
    value_decimal_places   INTEGER NOT NULL CHECK (value_decimal_places BETWEEN 0 AND 3),
    check_digit            INTEGER NOT NULL DEFAULT 0 CHECK (check_digit IN (0, 1)),
    active                 INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at             TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at             TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, code)
);

CREATE INDEX idx_scale_devices_warehouse
    ON scale_devices (tenant_id, warehouse_id);

CREATE TABLE product_scale_codes (
    id               TEXT PRIMARY KEY,
    tenant_id        TEXT NOT NULL REFERENCES tenants(id),
    scale_device_id  TEXT NOT NULL REFERENCES scale_devices(id) ON DELETE CASCADE,
    product_id       TEXT NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    plu              TEXT NOT NULL CHECK (length(plu) BETWEEN 1 AND 8),
    active           INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at       TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at       TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, scale_device_id, plu),
    UNIQUE (tenant_id, scale_device_id, product_id)
);

CREATE INDEX idx_product_scale_codes_product
    ON product_scale_codes (tenant_id, product_id);
