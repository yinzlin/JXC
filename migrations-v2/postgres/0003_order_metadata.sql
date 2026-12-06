ALTER TABLE products
    ADD CONSTRAINT products_metadata_object CHECK (jsonb_typeof(metadata) = 'object'),
    ADD CONSTRAINT products_metadata_size CHECK (octet_length(metadata::text) <= 16384);

ALTER TABLE purchase_orders
    ADD COLUMN metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    ADD CONSTRAINT purchase_orders_metadata_object CHECK (jsonb_typeof(metadata) = 'object'),
    ADD CONSTRAINT purchase_orders_metadata_size CHECK (octet_length(metadata::text) <= 16384);

ALTER TABLE sales_orders
    ADD COLUMN metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    ADD CONSTRAINT sales_orders_metadata_object CHECK (jsonb_typeof(metadata) = 'object'),
    ADD CONSTRAINT sales_orders_metadata_size CHECK (octet_length(metadata::text) <= 16384);
