-- Count snapshots may start at zero; other bill types are still constrained
-- by the domain when created.
ALTER TABLE stock_bill_details
    DROP CONSTRAINT IF EXISTS stock_bill_details_qty_check;
DO $$
DECLARE constraint_name TEXT;
BEGIN
    SELECT c.conname INTO constraint_name
    FROM pg_constraint c
    JOIN pg_class t ON t.oid=c.conrelid
    WHERE t.relname='stock_bill_details' AND c.contype='c'
      AND pg_get_constraintdef(c.oid) = 'CHECK (qty > 0)';
    IF constraint_name IS NOT NULL THEN
        EXECUTE format('ALTER TABLE stock_bill_details DROP CONSTRAINT %I', constraint_name);
    END IF;
END $$;
ALTER TABLE stock_bill_details
    ADD CONSTRAINT ck_stock_bill_details_qty_nonnegative CHECK (qty >= 0);
