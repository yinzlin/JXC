CREATE TABLE stock_bills (
    id                      TEXT PRIMARY KEY,
    tenant_id               TEXT NOT NULL REFERENCES tenants(id),
    bill_type               TEXT NOT NULL CHECK (bill_type IN (
        'purchase_in','sale_out','material_out','produce_in','return_in','return_out',
        'transfer','check','damage','other_in','other_out'
    )),
    bill_no                 TEXT NOT NULL CHECK (length(trim(bill_no)) BETWEEN 1 AND 64),
    bill_date               TEXT NOT NULL,
    partner_id              TEXT,
    warehouse_id            TEXT,
    target_warehouse_id     TEXT,
    transit_warehouse_id    TEXT,
    status                  TEXT NOT NULL CHECK (status IN (
        'draft','submitted','approved','executing','closed','void'
    )),
    source_bill_id          TEXT,
    source_doc_no           TEXT,
    remark                  TEXT,
    reason                  TEXT,
    responsible_employee_id TEXT,
    version                 INTEGER NOT NULL DEFAULT 0,
    created_at              TEXT NOT NULL,
    updated_at              TEXT NOT NULL,
    CONSTRAINT uq_stock_bills_tenant_no UNIQUE (tenant_id, bill_no),
    CONSTRAINT uq_stock_bills_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT fk_stock_bills_source FOREIGN KEY (tenant_id, source_bill_id)
        REFERENCES stock_bills(tenant_id, id),
    CONSTRAINT fk_stock_bills_warehouse FOREIGN KEY (tenant_id, warehouse_id)
        REFERENCES warehouses(tenant_id, id),
    CONSTRAINT fk_stock_bills_target FOREIGN KEY (tenant_id, target_warehouse_id)
        REFERENCES warehouses(tenant_id, id),
    CONSTRAINT fk_stock_bills_transit FOREIGN KEY (tenant_id, transit_warehouse_id)
        REFERENCES warehouses(tenant_id, id),
    CONSTRAINT ck_stock_bills_transfer_warehouses CHECK (
        bill_type <> 'transfer' OR (
            warehouse_id IS NOT NULL AND target_warehouse_id IS NOT NULL
            AND warehouse_id <> target_warehouse_id
        )
    )
);

CREATE INDEX idx_stock_bills_date ON stock_bills(tenant_id, bill_date, id);
CREATE INDEX idx_stock_bills_status ON stock_bills(tenant_id, status, bill_type);
CREATE INDEX idx_stock_bills_source ON stock_bills(tenant_id, source_bill_id);

CREATE TABLE stock_bill_details (
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL REFERENCES tenants(id),
    bill_id             TEXT NOT NULL,
    line_no             INTEGER NOT NULL CHECK (line_no > 0),
    sku_id              TEXT NOT NULL,
    batch_no            TEXT NOT NULL DEFAULT '',
    expire_date         TEXT,
    qty                 INTEGER NOT NULL CHECK (qty > 0),
    executed_qty        INTEGER NOT NULL DEFAULT 0 CHECK (executed_qty >= 0 AND executed_qty <= qty),
    unit_price          INTEGER,
    amount              INTEGER,
    cost_price          INTEGER,
    cost_amount         INTEGER,
    source_detail_id    TEXT,
    remark              TEXT,
    CONSTRAINT uq_stock_bill_details_line UNIQUE (tenant_id, bill_id, line_no),
    CONSTRAINT uq_stock_bill_details_id UNIQUE (tenant_id, id),
    CONSTRAINT fk_stock_bill_details_bill FOREIGN KEY (tenant_id, bill_id)
        REFERENCES stock_bills(tenant_id, id),
    CONSTRAINT fk_stock_bill_details_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id),
    CONSTRAINT ck_stock_bill_details_expire CHECK (
        expire_date IS NULL OR length(expire_date) = 10
    )
);

CREATE INDEX idx_stock_bill_details_sku ON stock_bill_details(tenant_id, sku_id, bill_id);
CREATE INDEX idx_stock_bill_details_source ON stock_bill_details(tenant_id, source_detail_id);

CREATE TABLE stock_bill_executions (
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL REFERENCES tenants(id),
    bill_id             TEXT NOT NULL,
    bill_detail_id      TEXT NOT NULL,
    direction           TEXT NOT NULL CHECK (direction IN ('in','out')),
    qty                 INTEGER NOT NULL CHECK (qty > 0),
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

CREATE INDEX idx_stock_bill_executions_detail
    ON stock_bill_executions(tenant_id, bill_detail_id, executed_at);

CREATE TABLE accounting_periods (
    id              TEXT PRIMARY KEY,
    tenant_id       TEXT NOT NULL REFERENCES tenants(id),
    period          TEXT NOT NULL CHECK (length(period) = 7),
    status          TEXT NOT NULL CHECK (status IN ('open','closed')),
    closed_at       TEXT,
    closed_by       TEXT,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    CONSTRAINT uq_accounting_periods_tenant_period UNIQUE (tenant_id, period)
);
