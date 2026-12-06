CREATE TABLE product_units (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    product_id TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 20),
    factor_to_base TEXT NOT NULL DEFAULT '1'
        CHECK (CAST(factor_to_base AS REAL) > 0),
    is_base INTEGER NOT NULL DEFAULT 0 CHECK (is_base IN (0, 1)),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (STRFTIME('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, product_id, name),
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, id, product_id),
    CHECK (is_base = 0 OR CAST(factor_to_base AS REAL) = 1),
    CHECK (is_base = 0 OR active = 1),
    FOREIGN KEY (tenant_id, product_id) REFERENCES products(tenant_id, id) DEFERRABLE INITIALLY DEFERRED
);
CREATE UNIQUE INDEX idx_product_units_one_base ON product_units(tenant_id, product_id)
    WHERE is_base = 1;
CREATE INDEX idx_product_units_product ON product_units(tenant_id, product_id, active, name);

INSERT INTO product_units (id, tenant_id, product_id, name, factor_to_base, is_base, active)
SELECT id, tenant_id, id, unit, '1', 1, 1 FROM products;

ALTER TABLE products ADD COLUMN base_unit_id TEXT REFERENCES product_units(id) DEFERRABLE INITIALLY DEFERRED;
UPDATE products SET base_unit_id = id;
CREATE TRIGGER trg_products_base_unit_insert BEFORE INSERT ON products
WHEN NEW.base_unit_id IS NULL
BEGIN SELECT RAISE(ABORT, 'base_unit_id is required'); END;
CREATE TRIGGER trg_products_base_unit_update BEFORE UPDATE OF base_unit_id ON products
WHEN NEW.base_unit_id IS NULL
BEGIN SELECT RAISE(ABORT, 'base_unit_id is required'); END;

ALTER TABLE purchase_order_lines ADD COLUMN unit_id TEXT REFERENCES product_units(id);
ALTER TABLE purchase_order_lines ADD COLUMN unit_name_snapshot TEXT NOT NULL DEFAULT '基准单位';
ALTER TABLE purchase_order_lines ADD COLUMN unit_factor TEXT NOT NULL DEFAULT '1' CHECK (CAST(unit_factor AS REAL) > 0);
ALTER TABLE purchase_order_lines ADD COLUMN base_quantity TEXT;
ALTER TABLE purchase_order_lines ADD COLUMN received_base_quantity TEXT NOT NULL DEFAULT '0' CHECK (CAST(received_base_quantity AS REAL) >= 0);
ALTER TABLE purchase_order_lines ADD COLUMN partner_product_name TEXT;
ALTER TABLE purchase_order_lines ADD COLUMN partner_product_code TEXT;
UPDATE purchase_order_lines
SET base_quantity = quantity,
    received_base_quantity = received_quantity,
    unit_name_snapshot = (
        SELECT p.unit FROM products p
        WHERE p.tenant_id = purchase_order_lines.tenant_id AND p.id = purchase_order_lines.product_id
    );
CREATE TRIGGER trg_purchase_lines_base_insert BEFORE INSERT ON purchase_order_lines
WHEN NEW.base_quantity IS NULL OR CAST(NEW.base_quantity AS REAL) <= 0
BEGIN SELECT RAISE(ABORT, 'base_quantity must be positive'); END;
CREATE TRIGGER trg_purchase_lines_base_update BEFORE UPDATE OF base_quantity ON purchase_order_lines
WHEN NEW.base_quantity IS NULL OR CAST(NEW.base_quantity AS REAL) <= 0
BEGIN SELECT RAISE(ABORT, 'base_quantity must be positive'); END;

ALTER TABLE sales_order_lines ADD COLUMN unit_id TEXT REFERENCES product_units(id);
ALTER TABLE sales_order_lines ADD COLUMN unit_name_snapshot TEXT NOT NULL DEFAULT '基准单位';
ALTER TABLE sales_order_lines ADD COLUMN unit_factor TEXT NOT NULL DEFAULT '1' CHECK (CAST(unit_factor AS REAL) > 0);
ALTER TABLE sales_order_lines ADD COLUMN base_quantity TEXT;
ALTER TABLE sales_order_lines ADD COLUMN shipped_base_quantity TEXT NOT NULL DEFAULT '0' CHECK (CAST(shipped_base_quantity AS REAL) >= 0);
ALTER TABLE sales_order_lines ADD COLUMN partner_product_name TEXT;
ALTER TABLE sales_order_lines ADD COLUMN partner_product_code TEXT;
UPDATE sales_order_lines
SET base_quantity = quantity,
    shipped_base_quantity = shipped_quantity,
    unit_name_snapshot = (
        SELECT p.unit FROM products p
        WHERE p.tenant_id = sales_order_lines.tenant_id AND p.id = sales_order_lines.product_id
    );
CREATE TRIGGER trg_sales_lines_base_insert BEFORE INSERT ON sales_order_lines
WHEN NEW.base_quantity IS NULL OR CAST(NEW.base_quantity AS REAL) <= 0
BEGIN SELECT RAISE(ABORT, 'base_quantity must be positive'); END;
CREATE TRIGGER trg_sales_lines_base_update BEFORE UPDATE OF base_quantity ON sales_order_lines
WHEN NEW.base_quantity IS NULL OR CAST(NEW.base_quantity AS REAL) <= 0
BEGIN SELECT RAISE(ABORT, 'base_quantity must be positive'); END;

ALTER TABLE stock_movements ADD COLUMN input_quantity TEXT;
ALTER TABLE stock_movements ADD COLUMN unit_id TEXT REFERENCES product_units(id);
ALTER TABLE stock_movements ADD COLUMN unit_name_snapshot TEXT NOT NULL DEFAULT '基准单位';
ALTER TABLE stock_movements ADD COLUMN unit_factor TEXT NOT NULL DEFAULT '1' CHECK (CAST(unit_factor AS REAL) > 0);
DROP TRIGGER trg_stock_movements_no_update;
DROP TRIGGER trg_stock_movements_no_delete;
UPDATE stock_movements
SET input_quantity = quantity,
    unit_name_snapshot = (
        SELECT p.unit FROM products p
        WHERE p.tenant_id = stock_movements.tenant_id AND p.id = stock_movements.product_id
    );
CREATE TRIGGER trg_stock_movements_no_update BEFORE UPDATE ON stock_movements
BEGIN SELECT RAISE(ABORT, 'stock_movements is append-only'); END;
CREATE TRIGGER trg_stock_movements_no_delete BEFORE DELETE ON stock_movements
BEGIN SELECT RAISE(ABORT, 'stock_movements is append-only'); END;
CREATE TRIGGER trg_stock_movements_input_insert BEFORE INSERT ON stock_movements
WHEN NEW.input_quantity IS NULL OR CAST(NEW.input_quantity AS REAL) = 0
BEGIN SELECT RAISE(ABORT, 'input_quantity must be nonzero'); END;
CREATE TRIGGER trg_stock_movements_input_update BEFORE UPDATE OF input_quantity ON stock_movements
WHEN NEW.input_quantity IS NULL OR CAST(NEW.input_quantity AS REAL) = 0
BEGIN SELECT RAISE(ABORT, 'input_quantity must be nonzero'); END;

CREATE INDEX idx_purchase_order_lines_unit ON purchase_order_lines(tenant_id, unit_id);
CREATE INDEX idx_sales_order_lines_unit ON sales_order_lines(tenant_id, unit_id);
CREATE INDEX idx_stock_movements_unit ON stock_movements(tenant_id, unit_id, created_at DESC);
