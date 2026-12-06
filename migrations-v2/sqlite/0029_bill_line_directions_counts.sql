-- Mixed-direction bills, physical count snapshots and return source links.

ALTER TABLE stock_bill_details ADD COLUMN post_direction TEXT
    CHECK (post_direction IN ('in','out'));
ALTER TABLE stock_bill_details ADD COLUMN counted_qty INTEGER;

-- SQLite cannot alter a CHECK constraint; rebuild the execution table so a
-- zero-difference count can still persist its idempotent execution record.
CREATE TABLE stock_bill_executions_new (
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL REFERENCES tenants(id),
    bill_id             TEXT NOT NULL,
    bill_detail_id      TEXT NOT NULL,
    direction           TEXT NOT NULL CHECK (direction IN ('in','out')),
    qty                 INTEGER NOT NULL CHECK (qty >= 0),
    cost_amount         INTEGER NOT NULL DEFAULT 0,
    idempotency_key     TEXT NOT NULL,
    executed_at         TEXT NOT NULL,
    created_by          TEXT,
    CONSTRAINT uq_stock_bill_executions_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_stock_bill_executions_key UNIQUE (tenant_id, idempotency_key, bill_detail_id),
    CONSTRAINT fk_executions_bill FOREIGN KEY (tenant_id, bill_id)
        REFERENCES stock_bills(tenant_id, id),
    CONSTRAINT fk_executions_detail FOREIGN KEY (tenant_id, bill_detail_id)
        REFERENCES stock_bill_details(tenant_id, id)
);

INSERT INTO stock_bill_executions_new
    (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount,idempotency_key,executed_at,created_by)
SELECT id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount,idempotency_key,executed_at,created_by
FROM stock_bill_executions;

DROP TABLE stock_bill_executions;
ALTER TABLE stock_bill_executions_new RENAME TO stock_bill_executions;

CREATE INDEX idx_stock_bill_executions_detail
    ON stock_bill_executions(tenant_id, bill_detail_id, executed_at);
