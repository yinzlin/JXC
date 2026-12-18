-- Task 15 daily reconciliation inspection: run summaries and located alerts.
CREATE TABLE reconciliation_run (
    id                 TEXT PRIMARY KEY,
    tenant_id          TEXT NOT NULL REFERENCES tenants(id),
    balanced           INTEGER NOT NULL CHECK (balanced IN (0, 1)),
    stocks_scanned     INTEGER NOT NULL CHECK (stocks_scanned >= 0),
    flows_scanned      INTEGER NOT NULL CHECK (flows_scanned >= 0),
    cost_flows_scanned INTEGER NOT NULL CHECK (cost_flows_scanned >= 0),
    issues_total       INTEGER NOT NULL CHECK (issues_total >= 0),
    quantity_issues    INTEGER NOT NULL CHECK (quantity_issues >= 0),
    cost_issues        INTEGER NOT NULL CHECK (cost_issues >= 0),
    flow_balance_issues INTEGER NOT NULL CHECK (flow_balance_issues >= 0),
    orphan_flow_issues INTEGER NOT NULL CHECK (orphan_flow_issues >= 0),
    truncated          INTEGER NOT NULL CHECK (truncated IN (0, 1)),
    scanned_at         TEXT NOT NULL,
    CONSTRAINT uq_reconciliation_run_tenant_id UNIQUE (tenant_id, id)
);

CREATE INDEX idx_reconciliation_run_tenant_scanned
    ON reconciliation_run(tenant_id, scanned_at DESC);

CREATE TABLE reconciliation_alert (
    id             TEXT PRIMARY KEY,
    tenant_id      TEXT NOT NULL REFERENCES tenants(id),
    run_id         TEXT NOT NULL,
    kind           TEXT NOT NULL CHECK (kind IN
        ('quantity_mismatch','cost_mismatch','flow_balance_mismatch','orphan_flow')),
    warehouse_id   TEXT NOT NULL,
    sku_id         TEXT NOT NULL,
    sku_code       TEXT NOT NULL,
    sku_name       TEXT NOT NULL,
    batch_no       TEXT NOT NULL,
    stock_id       TEXT,
    flow_id        TEXT,
    reference_type TEXT,
    reference_id   TEXT,
    expected       TEXT NOT NULL,
    actual         TEXT NOT NULL,
    difference     TEXT NOT NULL,
    message        TEXT NOT NULL,
    resolved       INTEGER NOT NULL DEFAULT 0 CHECK (resolved IN (0, 1)),
    resolved_at    TEXT,
    resolve_reason TEXT CHECK (resolve_reason IS NULL OR length(trim(resolve_reason)) BETWEEN 1 AND 500),
    created_at     TEXT NOT NULL,
    CONSTRAINT uq_reconciliation_alert_tenant_id UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, run_id) REFERENCES reconciliation_run(tenant_id, id)
);

CREATE INDEX idx_reconciliation_alert_tenant_status
    ON reconciliation_alert(tenant_id, resolved, created_at DESC);
CREATE INDEX idx_reconciliation_alert_tenant_warehouse
    ON reconciliation_alert(tenant_id, warehouse_id, resolved);
