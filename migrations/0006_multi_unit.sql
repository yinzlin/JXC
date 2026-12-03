CREATE TABLE product_units (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    product_id UUID NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 20),
    factor_to_base NUMERIC(20, 8) NOT NULL CHECK (factor_to_base > 0),
    is_base BOOLEAN NOT NULL DEFAULT FALSE,
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (tenant_id, product_id, name),
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, id, product_id),
    CHECK (NOT is_base OR factor_to_base = 1),
    CHECK (NOT is_base OR active),
    FOREIGN KEY (tenant_id, product_id) REFERENCES products(tenant_id, id) DEFERRABLE INITIALLY DEFERRED
);
CREATE UNIQUE INDEX idx_product_units_one_base ON product_units(tenant_id, product_id)
    WHERE is_base;
CREATE INDEX idx_product_units_product ON product_units(tenant_id, product_id, active, name);

INSERT INTO product_units (id, tenant_id, product_id, name, factor_to_base, is_base, active)
SELECT id, tenant_id, id, unit, 1, TRUE, TRUE FROM products;

ALTER TABLE products
    ADD COLUMN base_unit_id UUID,
    ADD FOREIGN KEY (tenant_id, base_unit_id, id)
        REFERENCES product_units(tenant_id, id, product_id) DEFERRABLE INITIALLY DEFERRED;
UPDATE products SET base_unit_id = id;
ALTER TABLE products ALTER COLUMN base_unit_id SET NOT NULL;

ALTER TABLE purchase_order_lines
    ADD COLUMN unit_id UUID,
    ADD COLUMN unit_name_snapshot TEXT NOT NULL DEFAULT '基准单位',
    ADD COLUMN unit_factor NUMERIC(20, 8) NOT NULL DEFAULT 1 CHECK (unit_factor > 0),
    ADD COLUMN base_quantity NUMERIC(18, 4),
    ADD COLUMN received_base_quantity NUMERIC(18, 4) NOT NULL DEFAULT 0 CHECK (received_base_quantity >= 0),
    ADD COLUMN partner_product_name TEXT,
    ADD COLUMN partner_product_code TEXT,
    ADD FOREIGN KEY (tenant_id, unit_id) REFERENCES product_units(tenant_id, id),
    ADD CONSTRAINT purchase_lines_base_received_nonnegative CHECK (received_base_quantity >= 0),
    ADD CONSTRAINT purchase_lines_partner_name_length CHECK (partner_product_name IS NULL OR length(partner_product_name) <= 200),
    ADD CONSTRAINT purchase_lines_partner_code_length CHECK (partner_product_code IS NULL OR length(partner_product_code) <= 64);
UPDATE purchase_order_lines
SET base_quantity = quantity,
    received_base_quantity = received_quantity,
    unit_name_snapshot = (
        SELECT p.unit FROM products p
        WHERE p.tenant_id = purchase_order_lines.tenant_id AND p.id = purchase_order_lines.product_id
    );
ALTER TABLE purchase_order_lines ALTER COLUMN base_quantity SET NOT NULL;
ALTER TABLE purchase_order_lines ADD CONSTRAINT purchase_lines_base_positive CHECK (base_quantity > 0);
ALTER TABLE purchase_order_lines ALTER COLUMN quantity TYPE NUMERIC(20, 6);
ALTER TABLE purchase_order_lines ALTER COLUMN received_quantity TYPE NUMERIC(20, 6);

ALTER TABLE sales_order_lines
    ADD COLUMN unit_id UUID,
    ADD COLUMN unit_name_snapshot TEXT NOT NULL DEFAULT '基准单位',
    ADD COLUMN unit_factor NUMERIC(20, 8) NOT NULL DEFAULT 1 CHECK (unit_factor > 0),
    ADD COLUMN base_quantity NUMERIC(18, 4),
    ADD COLUMN shipped_base_quantity NUMERIC(18, 4) NOT NULL DEFAULT 0 CHECK (shipped_base_quantity >= 0),
    ADD COLUMN partner_product_name TEXT,
    ADD COLUMN partner_product_code TEXT,
    ADD FOREIGN KEY (tenant_id, unit_id) REFERENCES product_units(tenant_id, id),
    ADD CONSTRAINT sales_lines_partner_name_length CHECK (partner_product_name IS NULL OR length(partner_product_name) <= 200),
    ADD CONSTRAINT sales_lines_partner_code_length CHECK (partner_product_code IS NULL OR length(partner_product_code) <= 64);
UPDATE sales_order_lines
SET base_quantity = quantity,
    shipped_base_quantity = shipped_quantity,
    unit_name_snapshot = (
        SELECT p.unit FROM products p
        WHERE p.tenant_id = sales_order_lines.tenant_id AND p.id = sales_order_lines.product_id
    );
ALTER TABLE sales_order_lines ALTER COLUMN base_quantity SET NOT NULL;
ALTER TABLE sales_order_lines ADD CONSTRAINT sales_lines_base_positive CHECK (base_quantity > 0);
ALTER TABLE sales_order_lines ALTER COLUMN quantity TYPE NUMERIC(20, 6);
ALTER TABLE sales_order_lines ALTER COLUMN shipped_quantity TYPE NUMERIC(20, 6);

ALTER TABLE stock_movements
    ADD COLUMN input_quantity NUMERIC(20, 6),
    ADD COLUMN unit_id UUID,
    ADD COLUMN unit_name_snapshot TEXT NOT NULL DEFAULT '基准单位',
    ADD COLUMN unit_factor NUMERIC(20, 8) NOT NULL DEFAULT 1 CHECK (unit_factor > 0),
    ADD FOREIGN KEY (tenant_id, unit_id) REFERENCES product_units(tenant_id, id);
DROP TRIGGER trg_stock_movements_append_only ON stock_movements;
UPDATE stock_movements
SET input_quantity = quantity,
    unit_name_snapshot = (
        SELECT p.unit FROM products p
        WHERE p.tenant_id = stock_movements.tenant_id AND p.id = stock_movements.product_id
    );
CREATE TRIGGER trg_stock_movements_append_only
BEFORE UPDATE OR DELETE ON stock_movements
FOR EACH ROW EXECUTE FUNCTION prevent_stock_movement_mutation();
ALTER TABLE stock_movements ALTER COLUMN input_quantity SET NOT NULL;
ALTER TABLE stock_movements ADD CONSTRAINT stock_movements_input_nonzero CHECK (input_quantity <> 0);

CREATE INDEX idx_purchase_order_lines_unit ON purchase_order_lines(tenant_id, unit_id);
CREATE INDEX idx_sales_order_lines_unit ON sales_order_lines(tenant_id, unit_id);
CREATE INDEX idx_stock_movements_unit ON stock_movements(tenant_id, unit_id, created_at DESC);
