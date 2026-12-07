-- In-transit transfers record three execution stages:
--   ship    : source warehouse out + transit warehouse in
--   receive : transit warehouse out + target warehouse in
--   shortage: transit warehouse loss out for the unreceived difference
-- Immediate (non-transit) bills keep the historical 'execute' stage.

ALTER TABLE stock_bill_executions
    ADD COLUMN stage TEXT NOT NULL DEFAULT 'execute'
    CHECK (stage IN ('execute','ship','receive','shortage'));

CREATE INDEX idx_stock_bill_executions_stage
    ON stock_bill_executions(tenant_id, bill_detail_id, stage);
