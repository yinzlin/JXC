CREATE TABLE departments (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    parent_id TEXT REFERENCES departments(id),
    code TEXT NOT NULL CHECK (length(trim(code)) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, code),
    CHECK (parent_id IS NULL OR parent_id <> id)
);

CREATE INDEX idx_departments_tenant_parent ON departments(tenant_id, parent_id);

CREATE TABLE employees (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    department_id TEXT REFERENCES departments(id),
    code TEXT NOT NULL CHECK (length(trim(code)) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 100),
    roles TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(roles) AND json_type(roles) = 'array'),
    phone TEXT CHECK (phone IS NULL OR length(phone) <= 50),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, code)
);

CREATE INDEX idx_employees_tenant_department ON employees(tenant_id, department_id);

CREATE TABLE unit_groups (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    code TEXT NOT NULL CHECK (length(trim(code)) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 100),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, code)
);

CREATE TABLE unit_group_units (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    unit_group_id TEXT NOT NULL REFERENCES unit_groups(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 50),
    factor_to_base TEXT NOT NULL CHECK (CAST(factor_to_base AS REAL) > 0),
    is_base INTEGER NOT NULL DEFAULT 0 CHECK (is_base IN (0, 1)),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, unit_group_id, name)
);

CREATE UNIQUE INDEX uq_unit_group_one_base ON unit_group_units(unit_group_id) WHERE is_base = 1;

CREATE TABLE dictionary_entries (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    dictionary_type TEXT NOT NULL CHECK (dictionary_type IN ('region', 'settlement_method', 'movement_type', 'currency', 'price_level')),
    code TEXT NOT NULL CHECK (length(trim(code)) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 100),
    sort_order INTEGER NOT NULL DEFAULT 0,
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, dictionary_type, code)
);

CREATE INDEX idx_dictionary_entries_tenant_type ON dictionary_entries(tenant_id, dictionary_type, sort_order, code);

CREATE TABLE system_settings (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    setting_key TEXT NOT NULL CHECK (length(trim(setting_key)) BETWEEN 1 AND 100),
    value_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(value_json)),
    description TEXT CHECK (description IS NULL OR length(description) <= 500),
    updated_by TEXT REFERENCES users(id),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, setting_key)
);

ALTER TABLE products ADD COLUMN purchase_allowed INTEGER NOT NULL DEFAULT 1 CHECK (purchase_allowed IN (0, 1));
ALTER TABLE products ADD COLUMN sales_allowed INTEGER NOT NULL DEFAULT 1 CHECK (sales_allowed IN (0, 1));
ALTER TABLE products ADD COLUMN production_consumable INTEGER NOT NULL DEFAULT 0 CHECK (production_consumable IN (0, 1));
ALTER TABLE products ADD COLUMN manufactured INTEGER NOT NULL DEFAULT 0 CHECK (manufactured IN (0, 1));
ALTER TABLE products ADD COLUMN unit_group_id TEXT REFERENCES unit_groups(id);
ALTER TABLE products ADD COLUMN reference_purchase_price TEXT CHECK (reference_purchase_price IS NULL OR CAST(reference_purchase_price AS REAL) >= 0);
ALTER TABLE products ADD COLUMN reference_sale_price TEXT CHECK (reference_sale_price IS NULL OR CAST(reference_sale_price AS REAL) >= 0);
ALTER TABLE products ADD COLUMN minimum_stock TEXT CHECK (minimum_stock IS NULL OR CAST(minimum_stock AS REAL) >= 0);
ALTER TABLE products ADD COLUMN maximum_stock TEXT CHECK (maximum_stock IS NULL OR CAST(maximum_stock AS REAL) >= 0);
ALTER TABLE products ADD COLUMN track_inventory INTEGER NOT NULL DEFAULT 1 CHECK (track_inventory IN (0, 1));
ALTER TABLE products ADD COLUMN allow_negative_stock INTEGER NOT NULL DEFAULT 0 CHECK (allow_negative_stock IN (0, 1));
ALTER TABLE products ADD COLUMN tax_rate TEXT NOT NULL DEFAULT '0' CHECK (CAST(tax_rate AS REAL) BETWEEN 0 AND 1);
ALTER TABLE products ADD COLUMN note TEXT CHECK (note IS NULL OR length(note) <= 500);

ALTER TABLE partners ADD COLUMN address TEXT CHECK (address IS NULL OR length(address) <= 300);
ALTER TABLE partners ADD COLUMN taxpayer_type TEXT CHECK (taxpayer_type IS NULL OR length(taxpayer_type) <= 50);
ALTER TABLE partners ADD COLUMN tax_number TEXT CHECK (tax_number IS NULL OR length(tax_number) <= 50);
ALTER TABLE partners ADD COLUMN invoice_address TEXT CHECK (invoice_address IS NULL OR length(invoice_address) <= 300);
ALTER TABLE partners ADD COLUMN invoice_phone TEXT CHECK (invoice_phone IS NULL OR length(invoice_phone) <= 50);
ALTER TABLE partners ADD COLUMN bank_account TEXT CHECK (bank_account IS NULL OR length(bank_account) <= 100);
ALTER TABLE partners ADD COLUMN credit_limit TEXT CHECK (credit_limit IS NULL OR CAST(credit_limit AS REAL) >= 0);
ALTER TABLE partners ADD COLUMN payment_term_days INTEGER NOT NULL DEFAULT 0 CHECK (payment_term_days BETWEEN 0 AND 3650);
ALTER TABLE partners ADD COLUMN region_id TEXT REFERENCES dictionary_entries(id);
ALTER TABLE partners ADD COLUMN note TEXT CHECK (note IS NULL OR length(note) <= 500);

ALTER TABLE warehouses ADD COLUMN warehouse_type TEXT NOT NULL DEFAULT 'normal' CHECK (warehouse_type = 'normal');
ALTER TABLE warehouses ADD COLUMN manager_id TEXT REFERENCES employees(id);
ALTER TABLE warehouses ADD COLUMN counts_for_availability INTEGER NOT NULL DEFAULT 1 CHECK (counts_for_availability IN (0, 1));
ALTER TABLE warehouses ADD COLUMN note TEXT CHECK (note IS NULL OR length(note) <= 500);
