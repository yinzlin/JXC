-- v2 batch stock, reservations, append-only quantity and cost ledgers.
-- All quantity/amount/cost columns are integer fixed point: qty/amount 4dp, cost 6dp.

CREATE TABLE stocks (
    id              TEXT PRIMARY KEY,
    tenant_id       TEXT NOT NULL REFERENCES tenants(id),
    warehouse_id    TEXT NOT NULL,
    sku_id          TEXT NOT NULL,
    batch_no        TEXT NOT NULL DEFAULT '' CHECK (length(batch_no) <= 64),
    expire_date     TEXT,
    qty             INTEGER NOT NULL DEFAULT 0,
    reserved_qty    INTEGER NOT NULL DEFAULT 0 CHECK (reserved_qty >= 0),
    avg_cost        INTEGER NOT NULL DEFAULT 0 CHECK (avg_cost >= 0),
    total_amount    INTEGER NOT NULL DEFAULT 0,
    version         INTEGER NOT NULL DEFAULT 0 CHECK (version >= 0),
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    CONSTRAINT uq_stocks_warehouse_sku_batch
        UNIQUE (tenant_id, warehouse_id, sku_id, batch_no),
    CONSTRAINT uq_stocks_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT ck_stocks_expire_date CHECK (expire_date IS NULL OR length(expire_date) = 10),
    CONSTRAINT fk_stocks_warehouse FOREIGN KEY (tenant_id, warehouse_id)
        REFERENCES warehouses(tenant_id, id),
    CONSTRAINT fk_stocks_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id)
);

CREATE INDEX idx_stocks_sku ON stocks(tenant_id, sku_id);
CREATE INDEX idx_stocks_expiry ON stocks(tenant_id, expire_date);

CREATE TABLE stock_reservations (
    id              TEXT PRIMARY KEY,
    tenant_id       TEXT NOT NULL REFERENCES tenants(id),
    stock_id        TEXT NOT NULL,
    warehouse_id    TEXT NOT NULL,
    sku_id          TEXT NOT NULL,
    batch_no        TEXT NOT NULL DEFAULT '',
    source_type     TEXT NOT NULL,
    source_id       TEXT NOT NULL,
    qty             INTEGER NOT NULL CHECK (qty > 0),
    status          TEXT NOT NULL CHECK (status IN ('active','released','consumed')),
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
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
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL REFERENCES tenants(id),
    warehouse_id        TEXT NOT NULL,
    sku_id              TEXT NOT NULL,
    batch_no            TEXT NOT NULL DEFAULT '',
    direction           TEXT NOT NULL CHECK (direction IN ('in','out')),
    movement_type       TEXT NOT NULL,
    qty                 INTEGER NOT NULL CHECK (qty > 0),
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
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL REFERENCES tenants(id),
    warehouse_id        TEXT NOT NULL,
    sku_id              TEXT NOT NULL,
    batch_no            TEXT NOT NULL DEFAULT '',
    bill_id             TEXT,
    bill_detail_id      TEXT,
    direction           TEXT NOT NULL CHECK (direction IN ('in','out','adjust')),
    qty                 INTEGER NOT NULL,
    unit_cost           INTEGER NOT NULL,
    amount              INTEGER NOT NULL,
    method              TEXT NOT NULL CHECK (method IN ('moving_avg','monthly_avg','fifo','specific')),
    cost_layer_id       TEXT,
    is_estimated        INTEGER NOT NULL DEFAULT 0 CHECK (is_estimated IN (0,1)),
    reversed            INTEGER NOT NULL DEFAULT 0 CHECK (reversed IN (0,1)),
    reversal_of         TEXT,
    occurred_at         TEXT NOT NULL,
    created_at          TEXT NOT NULL,
    CONSTRAINT uq_stock_cost_flows_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT fk_cost_flows_warehouse FOREIGN KEY (tenant_id, warehouse_id)
        REFERENCES warehouses(tenant_id, id),
    CONSTRAINT fk_cost_flows_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id)
);

CREATE INDEX idx_cost_flows_sku_time ON stock_cost_flows(tenant_id, sku_id, occurred_at, id);
CREATE INDEX idx_cost_flows_wh ON stock_cost_flows(tenant_id, warehouse_id, occurred_at);
CREATE INDEX idx_cost_flows_bill ON stock_cost_flows(tenant_id, bill_id);

CREATE TRIGGER trg_stock_flows_no_update BEFORE UPDATE ON stock_flows
BEGIN SELECT RAISE(ABORT, 'stock_flows is append-only'); END;
CREATE TRIGGER trg_stock_flows_no_delete BEFORE DELETE ON stock_flows
BEGIN SELECT RAISE(ABORT, 'stock_flows is append-only'); END;
CREATE TRIGGER trg_stock_cost_flows_no_delete BEFORE DELETE ON stock_cost_flows
BEGIN SELECT RAISE(ABORT, 'stock_cost_flows is append-only'); END;
-- Reversal status may only be changed from 0 to 1; financial rows stay immutable otherwise.
CREATE TRIGGER trg_stock_cost_flows_reversal_only BEFORE UPDATE ON stock_cost_flows
WHEN OLD.reversed <> 0 OR NEW.reversed NOT IN (0,1)
  OR NEW.id <> OLD.id OR NEW.tenant_id <> OLD.tenant_id
  OR NEW.amount <> OLD.amount OR NEW.qty <> OLD.qty
  OR NEW.unit_cost <> OLD.unit_cost OR NEW.direction <> OLD.direction
BEGIN SELECT RAISE(ABORT, 'stock_cost_flows only supports marking reversed'); END;
