-- Cost adjustment bills reuse the existing 'other_in' bill_type value to
-- keep the historical CHECK constraint stable. The flag maps the row back
-- to StockBillType::CostAdjust.

ALTER TABLE stock_bills ADD COLUMN is_cost_adjust BOOLEAN NOT NULL DEFAULT FALSE;
CREATE INDEX IF NOT EXISTS idx_stock_bills_cost_adjust
    ON stock_bills(tenant_id, is_cost_adjust) WHERE is_cost_adjust;

-- Allow amount-only adjustment rows (qty = 0) and their reverse postings.
ALTER TABLE stock_flows DROP CONSTRAINT IF EXISTS stock_flows_direction_check;
ALTER TABLE stock_flows DROP CONSTRAINT IF EXISTS stock_flows_qty_check;
DO $$
DECLARE constraint_name TEXT;
BEGIN
    SELECT c.conname INTO constraint_name
    FROM pg_constraint c
    JOIN pg_class t ON t.oid=c.conrelid
    WHERE t.relname='stock_flows' AND c.contype='c'
      AND pg_get_constraintdef(c.oid) = 'CHECK (qty > 0)';
    IF constraint_name IS NOT NULL THEN
        EXECUTE format('ALTER TABLE stock_flows DROP CONSTRAINT %I', constraint_name);
    END IF;
END $$;
ALTER TABLE stock_flows
    ADD CONSTRAINT ck_stock_flows_direction_adjust CHECK (direction IN ('in','out','adjust'));
ALTER TABLE stock_flows
    ADD CONSTRAINT ck_stock_flows_qty_nonnegative CHECK (qty >= 0);

-- Reverse postings mark the original quantity row; the existing trigger only
-- rejects actual business-column mutations, allowing reversed 0 -> 1 and
-- reversal_of to be set together.
ALTER TABLE stock_flows ADD COLUMN IF NOT EXISTS reversed BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE stock_flows ADD COLUMN IF NOT EXISTS reversal_of UUID;

-- Replace the append-only guard with the same narrow exception used by
-- stock_cost_flows: one 0 -> 1 reversal marker update, nothing else.
CREATE OR REPLACE FUNCTION reject_stock_flow_mutation() RETURNS trigger AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'stock_flows is append-only';
    END IF;
    IF OLD.reversed IS DISTINCT FROM FALSE
       OR NEW.reversed IS NOT TRUE
       OR NEW.id <> OLD.id OR NEW.tenant_id <> OLD.tenant_id
       OR NEW.qty <> OLD.qty OR NEW.direction <> OLD.direction
       OR NEW.warehouse_id <> OLD.warehouse_id OR NEW.sku_id <> OLD.sku_id
       OR NEW.batch_no <> OLD.batch_no THEN
        RAISE EXCEPTION 'stock_flows only supports marking reversed';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

ALTER TABLE stock_bill_executions DROP CONSTRAINT IF EXISTS stock_bill_executions_direction_check;
DO $$
DECLARE constraint_name TEXT;
BEGIN
    SELECT c.conname INTO constraint_name
    FROM pg_constraint c
    JOIN pg_class t ON t.oid=c.conrelid
    WHERE t.relname='stock_bill_executions' AND c.contype='c'
      AND pg_get_constraintdef(c.oid) = 'CHECK (direction IN (''in'', ''out''))';
    IF constraint_name IS NOT NULL THEN
        EXECUTE format('ALTER TABLE stock_bill_executions DROP CONSTRAINT %I', constraint_name);
    END IF;
END $$;
ALTER TABLE stock_bill_executions
    ADD CONSTRAINT ck_stock_bill_executions_direction_adjust
    CHECK (direction IN ('in','out','adjust'));

CREATE TABLE accounting_period_audits (
    id              UUID PRIMARY KEY,
    tenant_id       UUID NOT NULL REFERENCES tenants(id),
    period          VARCHAR(7) NOT NULL CHECK (length(period) = 7),
    action          TEXT NOT NULL CHECK (action IN ('close','reopen')),
    reason          TEXT,
    actor_id        UUID,
    created_at      TIMESTAMPTZ NOT NULL
);

CREATE INDEX idx_accounting_period_audits_period
    ON accounting_period_audits(tenant_id, period, created_at);
