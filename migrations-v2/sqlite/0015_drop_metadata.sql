-- no-transaction
PRAGMA foreign_keys = OFF;
BEGIN IMMEDIATE;

DROP TRIGGER trg_product_partner_links_role_insert;
DROP TRIGGER trg_product_partner_links_role_update;

CREATE TABLE products_v15 (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    sku TEXT NOT NULL,
    name TEXT NOT NULL,
    specification TEXT,
    unit TEXT NOT NULL,
    base_unit_id TEXT REFERENCES product_units(id) DEFERRABLE INITIALLY DEFERRED,
    category_id TEXT,
    purchase_allowed INTEGER NOT NULL DEFAULT 1 CHECK (purchase_allowed IN (0, 1)),
    sales_allowed INTEGER NOT NULL DEFAULT 1 CHECK (sales_allowed IN (0, 1)),
    production_consumable INTEGER NOT NULL DEFAULT 0 CHECK (production_consumable IN (0, 1)),
    manufactured INTEGER NOT NULL DEFAULT 0 CHECK (manufactured IN (0, 1)),
    unit_group_id TEXT REFERENCES unit_groups(id),
    reference_purchase_price TEXT CHECK (reference_purchase_price IS NULL OR CAST(reference_purchase_price AS REAL) >= 0),
    reference_sale_price TEXT CHECK (reference_sale_price IS NULL OR CAST(reference_sale_price AS REAL) >= 0),
    minimum_stock TEXT CHECK (minimum_stock IS NULL OR CAST(minimum_stock AS REAL) >= 0),
    maximum_stock TEXT CHECK (maximum_stock IS NULL OR CAST(maximum_stock AS REAL) >= 0),
    track_inventory INTEGER NOT NULL DEFAULT 1 CHECK (track_inventory IN (0, 1)),
    allow_negative_stock INTEGER NOT NULL DEFAULT 0 CHECK (allow_negative_stock IN (0, 1)),
    tax_rate TEXT NOT NULL DEFAULT '0' CHECK (CAST(tax_rate AS REAL) BETWEEN 0 AND 1),
    note TEXT CHECK (note IS NULL OR length(note) <= 500),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, sku),
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, category_id) REFERENCES product_categories(tenant_id, id)
);
INSERT INTO products_v15 (
    id, tenant_id, sku, name, specification, unit, base_unit_id, category_id,
    purchase_allowed, sales_allowed, production_consumable, manufactured,
    unit_group_id, reference_purchase_price, reference_sale_price, minimum_stock,
    maximum_stock, track_inventory, allow_negative_stock, tax_rate, note, active,
    created_at, updated_at
)
SELECT
    id, tenant_id, sku, name, specification, unit, base_unit_id, category_id,
    purchase_allowed, sales_allowed, production_consumable, manufactured,
    unit_group_id, reference_purchase_price, reference_sale_price, minimum_stock,
    maximum_stock, track_inventory, allow_negative_stock, tax_rate, note, active,
    created_at, updated_at
FROM products;
DROP TABLE products;
ALTER TABLE products_v15 RENAME TO products;
CREATE INDEX idx_products_tenant_name ON products(tenant_id, name);
CREATE INDEX idx_products_category ON products(tenant_id, category_id);
CREATE TRIGGER trg_products_base_unit_insert BEFORE INSERT ON products
WHEN NEW.base_unit_id IS NULL
BEGIN SELECT RAISE(ABORT, 'base_unit_id is required'); END;
CREATE TRIGGER trg_products_base_unit_update BEFORE UPDATE OF base_unit_id ON products
WHEN NEW.base_unit_id IS NULL
BEGIN SELECT RAISE(ABORT, 'base_unit_id is required'); END;
CREATE TRIGGER trg_product_partner_links_role_insert
BEFORE INSERT ON product_partner_links
WHEN NOT EXISTS (
    SELECT 1 FROM partners p
    WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.partner_id AND p.active = 1
      AND ((NEW.partner_role = 'supplier' AND p.is_supplier = 1)
        OR (NEW.partner_role = 'customer' AND p.is_customer = 1))
) OR NOT EXISTS (
    SELECT 1 FROM products p
    WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.product_id AND p.active = 1
)
BEGIN SELECT RAISE(ABORT, 'product or partner role mismatch or inactive'); END;
CREATE TRIGGER trg_product_partner_links_role_update
BEFORE UPDATE OF product_id, partner_id, partner_role ON product_partner_links
WHEN NOT EXISTS (
    SELECT 1 FROM partners p
    WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.partner_id AND p.active = 1
      AND ((NEW.partner_role = 'supplier' AND p.is_supplier = 1)
        OR (NEW.partner_role = 'customer' AND p.is_customer = 1))
) OR NOT EXISTS (
    SELECT 1 FROM products p
    WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.product_id AND p.active = 1
)
BEGIN SELECT RAISE(ABORT, 'product or partner role mismatch or inactive'); END;

CREATE TABLE purchase_orders_v15 (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    order_no TEXT NOT NULL,
    supplier_id TEXT NOT NULL REFERENCES partners(id),
    warehouse_id TEXT NOT NULL REFERENCES warehouses(id),
    status TEXT NOT NULL CHECK (status IN ('draft', 'submitted', 'partially_received', 'completed', 'cancelled')),
    total_amount TEXT NOT NULL DEFAULT '0' CHECK (CAST(total_amount AS REAL) >= 0),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, order_no)
);
INSERT INTO purchase_orders_v15 (
    id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount,
    created_at, updated_at
)
SELECT
    id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount,
    created_at, updated_at
FROM purchase_orders;
DROP TABLE purchase_orders;
ALTER TABLE purchase_orders_v15 RENAME TO purchase_orders;
CREATE INDEX idx_purchase_orders_tenant_created ON purchase_orders(tenant_id, created_at DESC);
CREATE INDEX idx_purchase_orders_tenant_status ON purchase_orders(tenant_id, status);

CREATE TABLE sales_orders_v15 (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    order_no TEXT NOT NULL,
    customer_id TEXT NOT NULL REFERENCES partners(id),
    warehouse_id TEXT NOT NULL REFERENCES warehouses(id),
    status TEXT NOT NULL CHECK (status IN ('draft', 'submitted', 'partially_shipped', 'completed', 'cancelled')),
    total_amount TEXT NOT NULL DEFAULT '0' CHECK (CAST(total_amount AS REAL) >= 0),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, order_no)
);
INSERT INTO sales_orders_v15 (
    id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount,
    created_at, updated_at
)
SELECT
    id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount,
    created_at, updated_at
FROM sales_orders;
DROP TABLE sales_orders;
ALTER TABLE sales_orders_v15 RENAME TO sales_orders;
CREATE INDEX idx_sales_orders_tenant_created ON sales_orders(tenant_id, created_at DESC);
CREATE INDEX idx_sales_orders_tenant_status ON sales_orders(tenant_id, status);

COMMIT;
PRAGMA foreign_keys = ON;
