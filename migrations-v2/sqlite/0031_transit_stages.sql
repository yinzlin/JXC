-- In-transit transfers record three execution stages:
--   ship    : source warehouse out + transit warehouse in
--   receive : transit warehouse out + target warehouse in
--   shortage: transit warehouse loss out for the unreceived difference
-- Immediate (non-transit) bills keep the historical 'execute' stage.
-- CHECK constraints cannot be added via ALTER in SQLite; the application
-- layer validates stage values and both engines share the same semantics.

ALTER TABLE stock_bill_executions ADD COLUMN stage TEXT NOT NULL DEFAULT 'execute';

CREATE INDEX idx_stock_bill_executions_stage
    ON stock_bill_executions(tenant_id, bill_detail_id, stage);
