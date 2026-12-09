-- Short-receipt closure is distinct from full receipt and cancellation.
DO $$
DECLARE constraint_name TEXT;
BEGIN
    FOR constraint_name IN
        SELECT c.conname
        FROM pg_constraint c
        JOIN pg_class t ON t.oid=c.conrelid
        WHERE t.relname='purchase_orders' AND c.contype='c'
          AND pg_get_constraintdef(c.oid) LIKE '%partially_received%'
          AND pg_get_constraintdef(c.oid) LIKE '%cancelled%'
    LOOP
        EXECUTE format('ALTER TABLE purchase_orders DROP CONSTRAINT %I', constraint_name);
    END LOOP;
END $$;

ALTER TABLE purchase_orders
    ADD CONSTRAINT ck_purchase_orders_status CHECK (
        status IN ('draft','submitted','partially_received','completed','cancelled','closed_short')
    ),
    ADD COLUMN close_reason TEXT,
    ADD COLUMN closed_at TIMESTAMPTZ,
    ADD COLUMN closed_by UUID REFERENCES users(id);
