ALTER TABLE purchase_orders
ADD COLUMN metadata TEXT NOT NULL DEFAULT '{}'
    CHECK (json_valid(metadata) AND json_type(metadata) = 'object' AND length(metadata) <= 16384);

ALTER TABLE sales_orders
ADD COLUMN metadata TEXT NOT NULL DEFAULT '{}'
    CHECK (json_valid(metadata) AND json_type(metadata) = 'object' AND length(metadata) <= 16384);
