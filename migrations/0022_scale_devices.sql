-- Phase 3: 多门店电子秤设备与商品 PLU 映射。
CREATE TABLE scale_devices (
    id                     UUID PRIMARY KEY,
    tenant_id              UUID NOT NULL REFERENCES tenants(id),
    warehouse_id           UUID REFERENCES warehouses(id),
    code                   TEXT NOT NULL,
    name                   TEXT NOT NULL,
    barcode_prefix         TEXT NOT NULL DEFAULT '',
    plu_length             INTEGER NOT NULL CHECK (plu_length BETWEEN 1 AND 8),
    value_kind             TEXT NOT NULL CHECK (value_kind IN ('weight', 'price')),
    value_digits           INTEGER NOT NULL CHECK (value_digits BETWEEN 1 AND 8),
    value_decimal_places   INTEGER NOT NULL CHECK (value_decimal_places BETWEEN 0 AND 3),
    check_digit            BOOLEAN NOT NULL DEFAULT FALSE,
    active                 BOOLEAN NOT NULL DEFAULT TRUE,
    created_at             TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at             TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, code)
);

CREATE INDEX idx_scale_devices_warehouse
    ON scale_devices (tenant_id, warehouse_id);

CREATE TABLE product_scale_codes (
    id               UUID PRIMARY KEY,
    tenant_id        UUID NOT NULL REFERENCES tenants(id),
    scale_device_id  UUID NOT NULL REFERENCES scale_devices(id) ON DELETE CASCADE,
    product_id       UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    plu              TEXT NOT NULL CHECK (length(plu) BETWEEN 1 AND 8),
    active           BOOLEAN NOT NULL DEFAULT TRUE,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, scale_device_id, plu),
    UNIQUE (tenant_id, scale_device_id, product_id)
);

CREATE INDEX idx_product_scale_codes_product
    ON product_scale_codes (tenant_id, product_id);
