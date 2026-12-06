CREATE TABLE stock_bills (
    id                      UUID PRIMARY KEY,
    tenant_id               UUID NOT NULL REFERENCES tenants(id),
    bill_type               TEXT NOT NULL CHECK (bill_type IN (
        'purchase_in','sale_out','material_out','produce_in','return_in','return_out',
        'transfer','check','damage','other_in','other_out'
    )),
    bill_no                 VARCHAR(64) NOT NULL CHECK (length(btrim(bill_no)) BETWEEN 1 AND 64),
    bill_date               TIMESTAMPTZ NOT NULL,
    partner_id              UUID,
    warehouse_id            UUID,
    target_warehouse_id     UUID,
    transit_warehouse_id    UUID,
    status                  TEXT NOT NULL CHECK (status IN (
        'draft','submitted','approved','executing','closed','void'
    )),
    source_bill_id          UUID,
    source_doc_no           TEXT,
    remark                  TEXT,
    reason                  TEXT,
    responsible_employee_id UUID,
    version                 INTEGER NOT NULL DEFAULT 0,
    created_at              TIMESTAMPTZ NOT NULL,
    updated_at              TIMESTAMPTZ NOT NULL,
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
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id),
    bill_id             UUID NOT NULL,
    line_no             INTEGER NOT NULL CHECK (line_no > 0),
    sku_id              UUID NOT NULL,
    batch_no            VARCHAR(64) NOT NULL DEFAULT '',
    expire_date        DATE,
    qty                 NUMERIC(18,4) NOT NULL CHECK (qty > 0),
    executed_qty        NUMERIC(18,4) NOT NULL DEFAULT 0 CHECK (executed_qty >= 0 AND executed_qty <= qty),
    unit_price          NUMERIC(18,6),
    amount              NUMERIC(18,4),
    cost_price          NUMERIC(18,6),
    cost_amount         NUMERIC(18,4),
    source_detail_id    UUID,
    remark              TEXT,
    CONSTRAINT uq_stock_bill_details_line UNIQUE (tenant_id, bill_id, line_no),
    CONSTRAINT uq_stock_bill_details_id UNIQUE (tenant_id, id),
    CONSTRAINT fk_stock_bill_details_bill FOREIGN KEY (tenant_id, bill_id)
        REFERENCES stock_bills(tenant_id, id),
    CONSTRAINT fk_stock_bill_details_sku FOREIGN KEY (tenant_id, sku_id)
        REFERENCES skus(tenant_id, id)
);

CREATE INDEX idx_stock_bill_details_sku ON stock_bill_details(tenant_id, sku_id, bill_id);
CREATE INDEX idx_stock_bill_details_source ON stock_bill_details(tenant_id, source_detail_id);

CREATE TABLE stock_bill_executions (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id),
    bill_id             UUID NOT NULL,
    bill_detail_id      UUID NOT NULL,
    direction           TEXT NOT NULL CHECK (direction IN ('in','out')),
    qty                 NUMERIC(18,4) NOT NULL CHECK (qty > 0),
    cost_amount         NUMERIC(18,4) NOT NULL DEFAULT 0,
    idempotency_key     TEXT NOT NULL,
    executed_at         TIMESTAMPTZ NOT NULL,
    created_by          UUID,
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
    id              UUID PRIMARY KEY,
    tenant_id       UUID NOT NULL REFERENCES tenants(id),
    period          TEXT NOT NULL CHECK (period ~ '^[0-9]{4}-(0[1-9]|1[0-2])$'),
    status          TEXT NOT NULL CHECK (status IN ('open','closed')),
    closed_at       TIMESTAMPTZ,
    closed_by       UUID,
    created_at      TIMESTAMPTZ NOT NULL,
    updated_at      TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_accounting_periods_tenant_period UNIQUE (tenant_id, period)
);
