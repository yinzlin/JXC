-- FIFO / specific costing layer registry.
-- A layer is an immutable receipt fact. Its remaining quantity and amount are
-- derived from unreversed cost flows that reference the layer, so reversing an
-- original issue automatically restores the layers it consumed.
-- All qty/amount/cost columns use the v2 integer fixed-point convention.

CREATE TABLE cost_layers (
    id              TEXT PRIMARY KEY,
    tenant_id       TEXT NOT NULL REFERENCES tenants(id),
    warehouse_id    TEXT NOT NULL,
    sku_id          TEXT NOT NULL,
    batch_no        TEXT NOT NULL DEFAULT '' CHECK (length(batch_no) <= 64),
    sequence        INTEGER NOT NULL CHECK (sequence > 0),
    qty             INTEGER NOT NULL CHECK (qty > 0),
    unit_cost       INTEGER NOT NULL CHECK (unit_cost >= 0),
    amount          INTEGER NOT NULL CHECK (amount >= 0),
    cost_flow_id    TEXT NOT NULL,
    created_at      TEXT NOT NULL,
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
