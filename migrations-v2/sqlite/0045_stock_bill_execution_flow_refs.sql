-- Attach the exact stock_flow / stock_cost_flow ids produced by an execute
-- call, so a later reverse_execute can locate and reverse them by id instead
-- of re-deriving from business logic alone. Both columns are nullable so the
-- migration does not break historical executions.

ALTER TABLE stock_bill_executions ADD COLUMN stock_flow_id TEXT;
ALTER TABLE stock_bill_executions ADD COLUMN stock_cost_flow_id TEXT;
CREATE INDEX IF NOT EXISTS idx_stock_bill_executions_flow
    ON stock_bill_executions(tenant_id, stock_flow_id);
