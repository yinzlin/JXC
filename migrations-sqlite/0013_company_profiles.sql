CREATE TABLE company_profiles (
    tenant_id TEXT PRIMARY KEY REFERENCES tenants(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
    unified_social_credit_code TEXT CHECK (unified_social_credit_code IS NULL OR length(unified_social_credit_code) <= 32),
    contact_name TEXT CHECK (contact_name IS NULL OR length(contact_name) <= 100),
    phone TEXT CHECK (phone IS NULL OR length(phone) <= 50),
    email TEXT CHECK (email IS NULL OR length(email) <= 254),
    address TEXT CHECK (address IS NULL OR length(address) <= 500),
    remark TEXT CHECK (remark IS NULL OR length(remark) <= 1000),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

INSERT INTO company_profiles (tenant_id, name, created_at, updated_at)
SELECT id, name, created_at, created_at
FROM tenants
WHERE true
ON CONFLICT (tenant_id) DO NOTHING;
