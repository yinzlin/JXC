ALTER TABLE products
    DROP CONSTRAINT IF EXISTS products_metadata_object,
    DROP CONSTRAINT IF EXISTS products_metadata_size,
    DROP COLUMN IF EXISTS metadata;

ALTER TABLE purchase_orders
    DROP CONSTRAINT IF EXISTS purchase_orders_metadata_object,
    DROP CONSTRAINT IF EXISTS purchase_orders_metadata_size,
    DROP COLUMN IF EXISTS metadata;

ALTER TABLE sales_orders
    DROP CONSTRAINT IF EXISTS sales_orders_metadata_object,
    DROP CONSTRAINT IF EXISTS sales_orders_metadata_size,
    DROP COLUMN IF EXISTS metadata;
