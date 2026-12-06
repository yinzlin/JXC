CREATE TABLE food_product_profiles (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    shelf_life_days INTEGER CHECK (shelf_life_days IS NULL OR shelf_life_days BETWEEN 1 AND 36500),
    track_batch BOOLEAN NOT NULL DEFAULT FALSE,
    track_expiry BOOLEAN NOT NULL DEFAULT FALSE,
    require_origin BOOLEAN NOT NULL DEFAULT FALSE,
    require_quarantine BOOLEAN NOT NULL DEFAULT FALSE,
    storage_condition TEXT CHECK (storage_condition IS NULL OR length(storage_condition) <= 100),
    origin TEXT CHECK (origin IS NULL OR length(origin) <= 200),
    allergens TEXT CHECK (allergens IS NULL OR length(allergens) <= 500),
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, product_id),
    CHECK (NOT track_expiry OR shelf_life_days IS NOT NULL),
    CHECK (NOT require_origin OR (origin IS NOT NULL AND length(btrim(origin)) > 0))
);

CREATE INDEX idx_food_product_profiles_tenant_product
    ON food_product_profiles(tenant_id, product_id);
