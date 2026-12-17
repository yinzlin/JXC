-- Full-month weighted-average closing. Provisional issue cost flows stay
-- untouched; each closing records the final cost and the per-flow difference.
ALTER TABLE stock_cost_flows ADD COLUMN closing_id UUID;
CREATE INDEX idx_cost_flows_closing
    ON stock_cost_flows(tenant_id, closing_id) WHERE closing_id IS NOT NULL;

CREATE TABLE month_end_closings (
    id                        UUID PRIMARY KEY,
    tenant_id                 UUID NOT NULL REFERENCES tenants(id),
    period                    TEXT NOT NULL CHECK (period ~ '^[0-9]{4}-(0[1-9]|1[0-2])$'),
    warehouse_id              UUID NOT NULL,
    sku_id                    UUID NOT NULL,
    status                    TEXT NOT NULL
        CHECK (status IN ('calculated','reviewed','locked','reopened')),
    opening_qty               NUMERIC(18,4) NOT NULL,
    opening_amount            NUMERIC(18,4) NOT NULL,
    receipt_qty               NUMERIC(18,4) NOT NULL,
    receipt_amount            NUMERIC(18,4) NOT NULL,
    available_qty             NUMERIC(18,4) NOT NULL,
    available_amount          NUMERIC(18,4) NOT NULL,
    final_avg_cost            NUMERIC(18,6) NOT NULL,
    issue_qty                 NUMERIC(18,4) NOT NULL,
    provisional_issue_amount  NUMERIC(18,4) NOT NULL,
    final_issue_amount        NUMERIC(18,4) NOT NULL,
    ending_qty                NUMERIC(18,4) NOT NULL,
    ending_amount_before      NUMERIC(18,4) NOT NULL,
    ending_amount_after       NUMERIC(18,4) NOT NULL,
    inventory_adjustment_amount NUMERIC(18,4) NOT NULL,
    calculated_by             UUID NOT NULL,
    calculated_at             TIMESTAMPTZ NOT NULL,
    reviewed_by               UUID,
    reviewed_at               TIMESTAMPTZ,
    locked_by                 UUID,
    locked_at                 TIMESTAMPTZ,
    reopened_by               UUID,
    reopened_at               TIMESTAMPTZ,
    reason                    TEXT CHECK (reason IS NULL OR char_length(reason) <= 500),
    created_at                TIMESTAMPTZ NOT NULL,
    updated_at                TIMESTAMPTZ NOT NULL,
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
    id                        UUID PRIMARY KEY,
    tenant_id                 UUID NOT NULL REFERENCES tenants(id),
    closing_id                UUID NOT NULL,
    cost_flow_id              UUID NOT NULL,
    quantity                  NUMERIC(18,4) NOT NULL,
    provisional_unit_cost     NUMERIC(18,6) NOT NULL,
    provisional_amount        NUMERIC(18,4) NOT NULL,
    final_unit_cost           NUMERIC(18,6) NOT NULL,
    final_amount              NUMERIC(18,4) NOT NULL,
    adjustment_amount         NUMERIC(18,4) NOT NULL,
    created_at                TIMESTAMPTZ NOT NULL,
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
