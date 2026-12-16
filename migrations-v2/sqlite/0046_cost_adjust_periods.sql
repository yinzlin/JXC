-- Cost adjustment bills reuse the existing 'other_in' bill_type value to
-- avoid rebuilding stock_bills' CHECK constraint. The flag maps the row back
-- to StockBillType::CostAdjust. Quantity/cost ledgers gain an 'adjust'
-- direction and zero-qty rows for amount-only changes and their reversals.

ALTER TABLE stock_bills ADD COLUMN is_cost_adjust INTEGER NOT NULL DEFAULT 0
    CHECK (is_cost_adjust IN (0,1));
CREATE INDEX IF NOT EXISTS idx_stock_bills_cost_adjust
    ON stock_bills(tenant_id, is_cost_adjust) WHERE is_cost_adjust = 1;

-- SQLite cannot alter CHECK constraints. Rebuild stock_flows with:
--   * direction in/out/adjust
--   * qty >= 0 (cost adjustments move no quantity)
--   * reversed/reversal_of so reverse_execute can mark original rows
-- The append-only triggers are recreated afterwards; only the 0 -> 1
-- reversal marker transition is allowed, mirroring stock_cost_flows.
CREATE TABLE stock_flows_new (
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL REFERENCES tenants(id),
    warehouse_id        TEXT NOT NULL,
    sku_id              TEXT NOT NULL,
    batch_no            TEXT NOT NULL DEFAULT '',
    direction           TEXT NOT NULL CHECK (direction IN ('in','out','adjust')),
    movement_type       TEXT NOT NULL,
    qty                 INTEGER NOT NULL CHECK (qty >= 0),
    qty_after           INTEGER NOT NULL,
    input_qty           INTEGER,
    unit_id             TEXT,
    unit_name_snapshot  TEXT,
    unit_factor         INTEGER,
    reference_type      TEXT NOT NULL,
    reference_id        TEXT NOT NULL,
    bill_id             TEXT,
    bill_detail_id      TEXT,
    source_line_key     TEXT NOT NULL,
    request_key         TEXT NOT NULL,
    occurred_at         TEXT NOT NULL,
    created_at          TEXT NOT NULL,
    reversed_by         TEXT,
    reversed            INTEGER NOT NULL DEFAULT 0 CHECK (reversed IN (0,1)),
    reversal_of         TEXT,
    CONSTRAINT uq_stock_flows_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_stock_flows_source UNIQUE (
        tenant_id, reference_type, reference_id, source_line_key, direction
    ),
    CONSTRAINT fk_stock_flows_warehouse FOREIGN KEY (tenant_id, warehouse_id)
        REFERENCES warehouses(tenant_id, id),
    CONSTRAINT fk_stock_flows_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id)
);

INSERT INTO stock_flows_new
    (id,tenant_id,warehouse_id,sku_id,batch_no,direction,movement_type,qty,qty_after,
     input_qty,unit_id,unit_name_snapshot,unit_factor,reference_type,reference_id,
     bill_id,bill_detail_id,source_line_key,request_key,occurred_at,created_at,reversed_by,
     reversed,reversal_of)
SELECT id,tenant_id,warehouse_id,sku_id,batch_no,direction,movement_type,qty,qty_after,
     input_qty,unit_id,unit_name_snapshot,unit_factor,reference_type,reference_id,
     bill_id,bill_detail_id,source_line_key,request_key,occurred_at,created_at,reversed_by,
     0,NULL
FROM stock_flows;

DROP TABLE stock_flows;
ALTER TABLE stock_flows_new RENAME TO stock_flows;

CREATE INDEX idx_stock_flows_sku_time ON stock_flows(tenant_id, sku_id, occurred_at, id);
CREATE INDEX idx_stock_flows_wh_time ON stock_flows(tenant_id, warehouse_id, occurred_at, id);
CREATE INDEX idx_stock_flows_bill ON stock_flows(tenant_id, bill_id);

CREATE TRIGGER trg_stock_flows_no_delete BEFORE DELETE ON stock_flows
BEGIN SELECT RAISE(ABORT, 'stock_flows is append-only'); END;
CREATE TRIGGER trg_stock_flows_reversal_only BEFORE UPDATE ON stock_flows
WHEN OLD.reversed <> 0 OR NEW.reversed <> 1
  OR NEW.id <> OLD.id OR NEW.tenant_id <> OLD.tenant_id
  OR NEW.qty <> OLD.qty OR NEW.direction <> OLD.direction
BEGIN SELECT RAISE(ABORT, 'stock_flows only supports marking reversed'); END;

-- Reverse executions of zero-qty adjustments and direction='adjust' must be
-- representable. Preserve the flow-reference columns added by 0045.
CREATE TABLE stock_bill_executions_new (
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL REFERENCES tenants(id),
    bill_id             TEXT NOT NULL,
    bill_detail_id      TEXT NOT NULL,
    direction           TEXT NOT NULL CHECK (direction IN ('in','out','adjust')),
    qty                 INTEGER NOT NULL CHECK (qty >= 0),
    cost_amount         INTEGER NOT NULL DEFAULT 0,
    idempotency_key     TEXT NOT NULL,
    executed_at         TEXT NOT NULL,
    created_by          TEXT,
    stage               TEXT NOT NULL DEFAULT 'execute',
    stock_flow_id       TEXT,
    stock_cost_flow_id  TEXT,
    CONSTRAINT uq_stock_bill_executions_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_stock_bill_executions_key UNIQUE (tenant_id, idempotency_key, bill_detail_id),
    CONSTRAINT fk_executions_bill FOREIGN KEY (tenant_id, bill_id)
        REFERENCES stock_bills(tenant_id, id),
    CONSTRAINT fk_executions_detail FOREIGN KEY (tenant_id, bill_detail_id)
        REFERENCES stock_bill_details(tenant_id, id)
);

INSERT INTO stock_bill_executions_new
    (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount,idempotency_key,
     executed_at,created_by,stage,stock_flow_id,stock_cost_flow_id)
SELECT id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount,idempotency_key,
     executed_at,created_by,stage,stock_flow_id,stock_cost_flow_id
FROM stock_bill_executions;

DROP TABLE stock_bill_executions;
ALTER TABLE stock_bill_executions_new RENAME TO stock_bill_executions;

CREATE INDEX idx_stock_bill_executions_detail
    ON stock_bill_executions(tenant_id, bill_detail_id, executed_at);
CREATE INDEX idx_stock_bill_executions_flow
    ON stock_bill_executions(tenant_id, stock_flow_id);
CREATE INDEX idx_stock_bill_executions_stage
    ON stock_bill_executions(tenant_id, bill_detail_id, stage);

-- Every close/reopen attempt is recorded for TR-10.3. The period row itself
-- keeps only the latest closer; this append-only table retains the full
-- action history including optional reasons.
CREATE TABLE accounting_period_audits (
    id              TEXT PRIMARY KEY,
    tenant_id       TEXT NOT NULL REFERENCES tenants(id),
    period          TEXT NOT NULL CHECK (length(period) = 7),
    action          TEXT NOT NULL CHECK (action IN ('close','reopen')),
    reason          TEXT,
    actor_id        TEXT,
    created_at      TEXT NOT NULL
);

CREATE INDEX idx_accounting_period_audits_period
    ON accounting_period_audits(tenant_id, period, created_at);
