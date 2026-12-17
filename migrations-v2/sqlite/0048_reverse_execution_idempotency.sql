-- 0048 reverse execution idempotency guard
-- 2026-12-17

-- Ensure each reversal request_key can appear at most once per (tenant, bill).
-- Only rows where reversal_key IS NOT NULL are covered by the index; regular
-- executions still share `reversal_key IS NULL`.
CREATE UNIQUE INDEX IF NOT EXISTS uq_stock_bill_executions_reversal
    ON stock_bill_executions(tenant_id, bill_id, reversal_key)
    WHERE reversal_key IS NOT NULL;
