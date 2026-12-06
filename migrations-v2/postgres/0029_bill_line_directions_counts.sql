-- Mixed-direction bills, physical count snapshots and return source links.

ALTER TABLE stock_bill_details ADD COLUMN post_direction TEXT
    CHECK (post_direction IN ('in','out'));
ALTER TABLE stock_bill_details ADD COLUMN counted_qty NUMERIC(18,4);

ALTER TABLE stock_bill_executions
    DROP CONSTRAINT IF EXISTS stock_bill_executions_qty_check;
DO $$
DECLARE constraint_name TEXT;
BEGIN
    SELECT c.conname INTO constraint_name
    FROM pg_constraint c
    JOIN pg_class t ON t.oid=c.conrelid
    WHERE t.relname='stock_bill_executions' AND c.contype='c'
      AND pg_get_constraintdef(c.oid) = 'CHECK (qty > 0)';
    IF constraint_name IS NOT NULL THEN
        EXECUTE format('ALTER TABLE stock_bill_executions DROP CONSTRAINT %I', constraint_name);
    END IF;
END $$;
ALTER TABLE stock_bill_executions
    ADD CONSTRAINT ck_stock_bill_executions_qty_nonnegative CHECK (qty >= 0);
