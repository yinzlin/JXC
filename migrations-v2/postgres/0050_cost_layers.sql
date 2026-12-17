-- FIFO / specific costing layer registry.
-- A layer is an immutable receipt fact. Its remaining quantity and amount are
-- derived from unreversed cost flows that reference the layer, so reversing an
-- original issue automatically restores the layers it consumed.
-- Numeric columns store raw fixed-point integers, matching the SQLite engine.

CREATE TABLE cost_layers (
    id              UUID PRIMARY KEY,
    tenant_id       UUID NOT NULL REFERENCES tenants(id),
    warehouse_id    UUID NOT NULL,
    sku_id          UUID NOT NULL,
    batch_no        VARCHAR(64) NOT NULL DEFAULT '',
    sequence        BIGINT NOT NULL CHECK (sequence > 0),
    qty             NUMERIC(18,4) NOT NULL CHECK (qty > 0),
    unit_cost       NUMERIC(18,6) NOT NULL CHECK (unit_cost >= 0),
    amount          NUMERIC(18,4) NOT NULL CHECK (amount >= 0),
    cost_flow_id    UUID NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_cost_layers_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_cost_layers_cost_flow UNIQUE (tenant_id, cost_flow_id),
    CONSTRAINT uq_cost_layers_sequence
        UNIQUE (tenant_id, warehouse_id, sku_id, batch_no, sequence),
    CONSTRAINT fk_cost_layers_warehouse FOREIGN KEY (tenant_id, warehouse_id)
        REFERENCES warehouses(tenant_id, id),
    CONSTRAINT fk_cost_layers_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id),
    CONSTRAINT fk_cost_layers_flow FOREIGN KEY (tenant_id, cost_flow_id)
        REFERENCES stock_cost_flows(tenant_id, id)
);

CREATE INDEX idx_cost_layers_stock
    ON cost_layers(tenant_id, warehouse_id, sku_id, batch_no, sequence, id);
