CREATE TABLE food_product_profiles (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    product_id TEXT NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    shelf_life_days INTEGER CHECK (shelf_life_days IS NULL OR shelf_life_days BETWEEN 1 AND 36500),
    track_batch INTEGER NOT NULL DEFAULT 0 CHECK (track_batch IN (0, 1)),
    track_expiry INTEGER NOT NULL DEFAULT 0 CHECK (track_expiry IN (0, 1)),
    require_origin INTEGER NOT NULL DEFAULT 0 CHECK (require_origin IN (0, 1)),
    require_quarantine INTEGER NOT NULL DEFAULT 0 CHECK (require_quarantine IN (0, 1)),
    storage_condition TEXT CHECK (storage_condition IS NULL OR length(storage_condition) <= 100),
    origin TEXT CHECK (origin IS NULL OR length(origin) <= 200),
    allergens TEXT CHECK (allergens IS NULL OR length(allergens) <= 500),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, product_id),
    CHECK (NOT track_expiry OR shelf_life_days IS NOT NULL),
    CHECK (NOT require_origin OR (origin IS NOT NULL AND length(trim(origin)) > 0))
);

CREATE INDEX idx_food_product_profiles_tenant_product
    ON food_product_profiles(tenant_id, product_id);
