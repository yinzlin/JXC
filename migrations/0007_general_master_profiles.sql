CREATE TABLE departments (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    parent_id UUID REFERENCES departments(id),
    code TEXT NOT NULL CHECK (length(btrim(code)) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 200),
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, code),
    CHECK (parent_id IS NULL OR parent_id <> id)
);

CREATE INDEX idx_departments_tenant_parent ON departments(tenant_id, parent_id);

CREATE TABLE employees (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    department_id UUID REFERENCES departments(id),
    code TEXT NOT NULL CHECK (length(btrim(code)) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 100),
    roles JSONB NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(roles) = 'array'),
    phone TEXT CHECK (phone IS NULL OR length(phone) <= 50),
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, code)
);

CREATE INDEX idx_employees_tenant_department ON employees(tenant_id, department_id);

CREATE TABLE unit_groups (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    code TEXT NOT NULL CHECK (length(btrim(code)) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 100),
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, code)
);

CREATE TABLE unit_group_units (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    unit_group_id UUID NOT NULL REFERENCES unit_groups(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 50),
    factor_to_base NUMERIC(18, 6) NOT NULL CHECK (factor_to_base > 0),
    is_base BOOLEAN NOT NULL DEFAULT FALSE,
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, unit_group_id, name)
);

CREATE UNIQUE INDEX uq_unit_group_one_base ON unit_group_units(unit_group_id) WHERE is_base;

CREATE TABLE dictionary_entries (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    dictionary_type TEXT NOT NULL CHECK (dictionary_type IN ('region', 'settlement_method', 'movement_type', 'currency', 'price_level')),
    code TEXT NOT NULL CHECK (length(btrim(code)) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 100),
    sort_order INTEGER NOT NULL DEFAULT 0,
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, dictionary_type, code)
);

CREATE INDEX idx_dictionary_entries_tenant_type ON dictionary_entries(tenant_id, dictionary_type, sort_order, code);

CREATE TABLE system_settings (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    setting_key TEXT NOT NULL CHECK (length(btrim(setting_key)) BETWEEN 1 AND 100),
    value_json JSONB NOT NULL CHECK (jsonb_typeof(value_json) IN ('object', 'array', 'string', 'number', 'boolean', 'null')),
    description TEXT CHECK (description IS NULL OR length(description) <= 500),
    updated_by UUID REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, setting_key)
);

ALTER TABLE products
    ADD COLUMN purchase_allowed BOOLEAN NOT NULL DEFAULT TRUE,
    ADD COLUMN sales_allowed BOOLEAN NOT NULL DEFAULT TRUE,
    ADD COLUMN production_consumable BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN manufactured BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN unit_group_id UUID REFERENCES unit_groups(id),
    ADD COLUMN reference_purchase_price NUMERIC(18, 4) CHECK (reference_purchase_price >= 0),
    ADD COLUMN reference_sale_price NUMERIC(18, 4) CHECK (reference_sale_price >= 0),
    ADD COLUMN minimum_stock NUMERIC(18, 4) CHECK (minimum_stock >= 0),
    ADD COLUMN maximum_stock NUMERIC(18, 4) CHECK (maximum_stock >= 0),
    ADD COLUMN track_inventory BOOLEAN NOT NULL DEFAULT TRUE,
    ADD COLUMN allow_negative_stock BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN tax_rate NUMERIC(9, 6) NOT NULL DEFAULT 0 CHECK (tax_rate BETWEEN 0 AND 1),
    ADD COLUMN note TEXT CHECK (note IS NULL OR length(note) <= 500),
    ADD CONSTRAINT ck_products_stock_range CHECK (minimum_stock IS NULL OR maximum_stock IS NULL OR minimum_stock <= maximum_stock);

ALTER TABLE partners
    ADD COLUMN address TEXT CHECK (address IS NULL OR length(address) <= 300),
    ADD COLUMN taxpayer_type TEXT CHECK (taxpayer_type IS NULL OR length(taxpayer_type) <= 50),
    ADD COLUMN tax_number TEXT CHECK (tax_number IS NULL OR length(tax_number) <= 50),
    ADD COLUMN invoice_address TEXT CHECK (invoice_address IS NULL OR length(invoice_address) <= 300),
    ADD COLUMN invoice_phone TEXT CHECK (invoice_phone IS NULL OR length(invoice_phone) <= 50),
    ADD COLUMN bank_account TEXT CHECK (bank_account IS NULL OR length(bank_account) <= 100),
    ADD COLUMN credit_limit NUMERIC(18, 4) CHECK (credit_limit >= 0),
    ADD COLUMN payment_term_days INTEGER NOT NULL DEFAULT 0 CHECK (payment_term_days BETWEEN 0 AND 3650),
    ADD COLUMN region_id UUID REFERENCES dictionary_entries(id),
    ADD COLUMN note TEXT CHECK (note IS NULL OR length(note) <= 500);

ALTER TABLE warehouses
    ADD COLUMN warehouse_type TEXT NOT NULL DEFAULT 'normal' CHECK (warehouse_type = 'normal'),
    ADD COLUMN manager_id UUID REFERENCES employees(id),
    ADD COLUMN counts_for_availability BOOLEAN NOT NULL DEFAULT TRUE,
    ADD COLUMN note TEXT CHECK (note IS NULL OR length(note) <= 500);
