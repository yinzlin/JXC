-- Full-month weighted-average closing. Provisional issue cost flows stay
-- untouched; each closing records the final cost and the per-flow difference.
ALTER TABLE stock_cost_flows ADD COLUMN closing_id TEXT;
CREATE INDEX idx_cost_flows_closing
    ON stock_cost_flows(tenant_id, closing_id) WHERE closing_id IS NOT NULL;

CREATE TABLE month_end_closings (
    id                        TEXT PRIMARY KEY,
    tenant_id                 TEXT NOT NULL REFERENCES tenants(id),
    period                    TEXT NOT NULL CHECK (length(period) = 7),
    warehouse_id              TEXT NOT NULL,
    sku_id                    TEXT NOT NULL,
    status                    TEXT NOT NULL
        CHECK (status IN ('calculated','reviewed','locked','reopened')),
    opening_qty               INTEGER NOT NULL,
    opening_amount            INTEGER NOT NULL,
    receipt_qty               INTEGER NOT NULL,
    receipt_amount            INTEGER NOT NULL,
    available_qty             INTEGER NOT NULL,
    available_amount          INTEGER NOT NULL,
    final_avg_cost            INTEGER NOT NULL,
    issue_qty                 INTEGER NOT NULL,
    provisional_issue_amount  INTEGER NOT NULL,
    final_issue_amount        INTEGER NOT NULL,
    ending_qty                INTEGER NOT NULL,
    ending_amount_before      INTEGER NOT NULL,
    ending_amount_after       INTEGER NOT NULL,
    inventory_adjustment_amount INTEGER NOT NULL,
    calculated_by             TEXT NOT NULL,
    calculated_at             TEXT NOT NULL,
    reviewed_by               TEXT,
    reviewed_at               TEXT,
    locked_by                 TEXT,
    locked_at                 TEXT,
    reopened_by               TEXT,
    reopened_at               TEXT,
    reason                    TEXT CHECK (reason IS NULL OR length(reason) <= 500),
    created_at                TEXT NOT NULL,
    updated_at                TEXT NOT NULL,
    CONSTRAINT uq_month_end_closings_tenant_id UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, warehouse_id) REFERENCES warehouses(tenant_id, id),
    FOREIGN KEY (tenant_id, sku_id) REFERENCES skus(tenant_id, id),
    FOREIGN KEY (tenant_id, calculated_by) REFERENCES users(tenant_id, id),
    FOREIGN KEY (tenant_id, reviewed_by) REFERENCES users(tenant_id, id),
    FOREIGN KEY (tenant_id, locked_by) REFERENCES users(tenant_id, id),
    FOREIGN KEY (tenant_id, reopened_by) REFERENCES users(tenant_id, id)
);

CREATE INDEX idx_month_end_closings_scope
    ON month_end_closings(tenant_id, period, warehouse_id, sku_id, created_at DESC);

-- Reopened rows remain historical; only one active closing per scope.
CREATE UNIQUE INDEX uq_month_end_closings_active
    ON month_end_closings(tenant_id, period, warehouse_id, sku_id)
    WHERE status IN ('calculated','reviewed','locked');

CREATE TABLE month_end_adjustments (
    id                        TEXT PRIMARY KEY,
    tenant_id                 TEXT NOT NULL REFERENCES tenants(id),
    closing_id                TEXT NOT NULL,
    cost_flow_id              TEXT NOT NULL,
    quantity                  INTEGER NOT NULL,
    provisional_unit_cost     INTEGER NOT NULL,
    provisional_amount        INTEGER NOT NULL,
    final_unit_cost           INTEGER NOT NULL,
    final_amount              INTEGER NOT NULL,
    adjustment_amount         INTEGER NOT NULL,
    created_at                TEXT NOT NULL,
    CONSTRAINT uq_month_end_adjustments_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_month_end_adjustments_flow
        UNIQUE (tenant_id, closing_id, cost_flow_id),
    FOREIGN KEY (tenant_id, closing_id)
        REFERENCES month_end_closings(tenant_id, id),
    FOREIGN KEY (tenant_id, cost_flow_id)
        REFERENCES stock_cost_flows(tenant_id, id)
);

CREATE INDEX idx_month_end_adjustments_closing
    ON month_end_adjustments(tenant_id, closing_id, cost_flow_id);
