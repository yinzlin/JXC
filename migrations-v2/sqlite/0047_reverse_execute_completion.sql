-- Task 10 reverse-execute completion. Original execution rows are immutable
-- history; reversed=1 excludes them from remaining/returnable/in-transit sums
-- while keeping idempotency keys and audit traceability.

ALTER TABLE stock_bill_executions ADD COLUMN reversed INTEGER NOT NULL DEFAULT 0
    CHECK (reversed IN (0,1));
ALTER TABLE stock_bill_executions ADD COLUMN reversal_key TEXT;

-- A cost-flow row can now point at the exact quantity-flow row that produced
-- it, which lets reversal handle transfer double postings and zero-difference
-- count bills without guessing from direction alone.
ALTER TABLE stock_cost_flows ADD COLUMN stock_flow_id TEXT;
CREATE INDEX IF NOT EXISTS idx_stock_cost_flows_stock_flow
    ON stock_cost_flows(tenant_id, stock_flow_id);

CREATE INDEX IF NOT EXISTS idx_stock_bill_executions_reversal
    ON stock_bill_executions(tenant_id, bill_id, reversed);
