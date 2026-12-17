-- Opening stock lines are keyed per batch in v2. Replace the legacy
-- (tenant, initialization, warehouse, product) unique constraint with a
-- batch-aware key. Constraint names are resolved by column set because SQLx
-- and PostgreSQL may truncate generated identifiers.

DO $$
DECLARE
    old_constraint text;
BEGIN
    SELECT conname INTO old_constraint
    FROM pg_constraint
    WHERE conrelid = 'opening_stock_lines'::regclass
      AND contype = 'u'
      AND conkey = ARRAY[
          (SELECT attnum FROM pg_attribute WHERE attrelid = 'opening_stock_lines'::regclass AND attname = 'tenant_id' AND attnum > 0),
          (SELECT attnum FROM pg_attribute WHERE attrelid = 'opening_stock_lines'::regclass AND attname = 'initialization_id' AND attnum > 0),
          (SELECT attnum FROM pg_attribute WHERE attrelid = 'opening_stock_lines'::regclass AND attname = 'warehouse_id' AND attnum > 0),
          (SELECT attnum FROM pg_attribute WHERE attrelid = 'opening_stock_lines'::regclass AND attname = 'product_id' AND attnum > 0)
      ]::smallint[];
    IF old_constraint IS NOT NULL THEN
        EXECUTE format('ALTER TABLE opening_stock_lines DROP CONSTRAINT %I', old_constraint);
    END IF;

    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint
        WHERE conrelid = 'opening_stock_lines'::regclass
          AND conname = 'uq_opening_stock_lines_batch'
    ) THEN
        ALTER TABLE opening_stock_lines
            ADD CONSTRAINT uq_opening_stock_lines_batch
            UNIQUE (tenant_id, initialization_id, warehouse_id, product_id, batch_no);
    END IF;
END $$;
