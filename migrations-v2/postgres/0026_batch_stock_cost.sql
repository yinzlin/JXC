-- v2 batch stock, reservations, append-only quantity and cost ledgers.

CREATE TABLE stocks (
    id              UUID PRIMARY KEY,
    tenant_id       UUID NOT NULL REFERENCES tenants(id),
    warehouse_id    UUID NOT NULL,
    sku_id          UUID NOT NULL,
    batch_no        VARCHAR(64) NOT NULL DEFAULT '',
    expire_date     DATE,
    qty             NUMERIC(18,4) NOT NULL DEFAULT 0,
    reserved_qty    NUMERIC(18,4) NOT NULL DEFAULT 0 CHECK (reserved_qty >= 0),
    avg_cost        NUMERIC(18,6) NOT NULL DEFAULT 0 CHECK (avg_cost >= 0),
    total_amount    NUMERIC(18,4) NOT NULL DEFAULT 0,
    version         INTEGER NOT NULL DEFAULT 0 CHECK (version >= 0),
    created_at      TIMESTAMPTZ NOT NULL,
    updated_at      TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_stocks_warehouse_sku_batch
        UNIQUE (tenant_id, warehouse_id, sku_id, batch_no),
    CONSTRAINT uq_stocks_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT fk_stocks_warehouse FOREIGN KEY (tenant_id, warehouse_id)
        REFERENCES warehouses(tenant_id, id),
    CONSTRAINT fk_stocks_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id)
);

CREATE INDEX idx_stocks_sku ON stocks(tenant_id, sku_id);
CREATE INDEX idx_stocks_expiry ON stocks(tenant_id, expire_date);

CREATE TABLE stock_reservations (
    id              UUID PRIMARY KEY,
    tenant_id       UUID NOT NULL REFERENCES tenants(id),
    stock_id        UUID NOT NULL,
    warehouse_id    UUID NOT NULL,
    sku_id          UUID NOT NULL,
    batch_no        VARCHAR(64) NOT NULL DEFAULT '',
    source_type     TEXT NOT NULL,
    source_id       UUID NOT NULL,
    qty             NUMERIC(18,4) NOT NULL CHECK (qty > 0),
    status          TEXT NOT NULL CHECK (status IN ('active','released','consumed')),
    created_at      TIMESTAMPTZ NOT NULL,
    updated_at      TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_stock_reservations_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT fk_reservations_stock FOREIGN KEY (tenant_id, stock_id)
        REFERENCES stocks(tenant_id, id),
    CONSTRAINT fk_reservations_warehouse FOREIGN KEY (tenant_id, warehouse_id)
        REFERENCES warehouses(tenant_id, id),
    CONSTRAINT fk_reservations_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id)
);

CREATE INDEX idx_reservations_source ON stock_reservations(tenant_id, source_type, source_id, status);

CREATE TABLE stock_flows (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id),
    warehouse_id        UUID NOT NULL,
    sku_id              UUID NOT NULL,
    batch_no            VARCHAR(64) NOT NULL DEFAULT '',
    direction           TEXT NOT NULL CHECK (direction IN ('in','out')),
    movement_type       TEXT NOT NULL,
    qty                 NUMERIC(18,4) NOT NULL CHECK (qty > 0),
    qty_after           NUMERIC(18,4) NOT NULL,
    input_qty           NUMERIC(18,4),
    unit_id             UUID,
    unit_name_snapshot  TEXT,
    unit_factor         NUMERIC(18,6),
    reference_type      TEXT NOT NULL,
    reference_id        TEXT NOT NULL,
    bill_id             UUID,
    bill_detail_id      UUID,
    source_line_key     TEXT NOT NULL,
    request_key         TEXT NOT NULL,
    occurred_at         TIMESTAMPTZ NOT NULL,
    created_at          TIMESTAMPTZ NOT NULL,
    reversed_by         UUID,
    CONSTRAINT uq_stock_flows_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT uq_stock_flows_source UNIQUE (
        tenant_id, reference_type, reference_id, source_line_key, direction
    ),
    CONSTRAINT fk_stock_flows_warehouse FOREIGN KEY (tenant_id, warehouse_id)
        REFERENCES warehouses(tenant_id, id),
    CONSTRAINT fk_stock_flows_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id)
);

CREATE INDEX idx_stock_flows_sku_time ON stock_flows(tenant_id, sku_id, occurred_at, id);
CREATE INDEX idx_stock_flows_wh_time ON stock_flows(tenant_id, warehouse_id, occurred_at, id);
CREATE INDEX idx_stock_flows_bill ON stock_flows(tenant_id, bill_id);

CREATE TABLE stock_cost_flows (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id),
    warehouse_id        UUID NOT NULL,
    sku_id              UUID NOT NULL,
    batch_no            VARCHAR(64) NOT NULL DEFAULT '',
    bill_id             UUID,
    bill_detail_id      UUID,
    direction           TEXT NOT NULL CHECK (direction IN ('in','out','adjust')),
    qty                 NUMERIC(18,4) NOT NULL,
    unit_cost           NUMERIC(18,6) NOT NULL,
    amount              NUMERIC(18,4) NOT NULL,
    method              TEXT NOT NULL CHECK (method IN ('moving_avg','monthly_avg','fifo','specific')),
    cost_layer_id       UUID,
    is_estimated        BOOLEAN NOT NULL DEFAULT FALSE,
    reversed            BOOLEAN NOT NULL DEFAULT FALSE,
    reversal_of         UUID,
    occurred_at         TIMESTAMPTZ NOT NULL,
    created_at          TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_stock_cost_flows_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT fk_cost_flows_warehouse FOREIGN KEY (tenant_id, warehouse_id)
        REFERENCES warehouses(tenant_id, id),
    CONSTRAINT fk_cost_flows_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id)
);

CREATE INDEX idx_cost_flows_sku_time ON stock_cost_flows(tenant_id, sku_id, occurred_at, id);
CREATE INDEX idx_cost_flows_wh ON stock_cost_flows(tenant_id, warehouse_id, occurred_at);
CREATE INDEX idx_cost_flows_bill ON stock_cost_flows(tenant_id, bill_id);

CREATE OR REPLACE FUNCTION reject_stock_flow_mutation() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'stock_flows is append-only';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trg_stock_flows_no_update BEFORE UPDATE OR DELETE ON stock_flows
FOR EACH ROW EXECUTE FUNCTION reject_stock_flow_mutation();

CREATE OR REPLACE FUNCTION protect_stock_cost_flow() RETURNS trigger AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'stock_cost_flows is append-only';
    END IF;
    IF OLD.reversed IS DISTINCT FROM FALSE
       OR NEW.id <> OLD.id OR NEW.tenant_id <> OLD.tenant_id
       OR NEW.amount <> OLD.amount OR NEW.qty <> OLD.qty
       OR NEW.unit_cost <> OLD.unit_cost OR NEW.direction <> OLD.direction THEN
        RAISE EXCEPTION 'stock_cost_flows only supports marking reversed';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trg_stock_cost_flows_protect BEFORE UPDATE OR DELETE ON stock_cost_flows
FOR EACH ROW EXECUTE FUNCTION protect_stock_cost_flow();
