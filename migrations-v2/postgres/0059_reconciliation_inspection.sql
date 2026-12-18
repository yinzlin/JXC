-- Task 15 daily reconciliation inspection: run summaries and located alerts.
CREATE TABLE reconciliation_run (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id),
    balanced            BOOLEAN NOT NULL,
    stocks_scanned      BIGINT NOT NULL CHECK (stocks_scanned >= 0),
    flows_scanned       BIGINT NOT NULL CHECK (flows_scanned >= 0),
    cost_flows_scanned  BIGINT NOT NULL CHECK (cost_flows_scanned >= 0),
    issues_total        BIGINT NOT NULL CHECK (issues_total >= 0),
    quantity_issues     BIGINT NOT NULL CHECK (quantity_issues >= 0),
    cost_issues         BIGINT NOT NULL CHECK (cost_issues >= 0),
    flow_balance_issues BIGINT NOT NULL CHECK (flow_balance_issues >= 0),
    orphan_flow_issues  BIGINT NOT NULL CHECK (orphan_flow_issues >= 0),
    truncated           BOOLEAN NOT NULL,
    scanned_at          TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_reconciliation_run_tenant_id UNIQUE (tenant_id, id)
);

CREATE INDEX idx_reconciliation_run_tenant_scanned
    ON reconciliation_run(tenant_id, scanned_at DESC);

CREATE TABLE reconciliation_alert (
    id             UUID PRIMARY KEY,
    tenant_id      UUID NOT NULL REFERENCES tenants(id),
    run_id         UUID NOT NULL,
    kind           VARCHAR(32) NOT NULL CHECK (kind IN
        ('quantity_mismatch','cost_mismatch','flow_balance_mismatch','orphan_flow')),
    warehouse_id   UUID NOT NULL,
    sku_id         UUID NOT NULL,
    sku_code       VARCHAR(64) NOT NULL,
    sku_name       VARCHAR(255) NOT NULL,
    batch_no       VARCHAR(128) NOT NULL,
    stock_id       UUID,
    flow_id        UUID,
    reference_type VARCHAR(64),
    reference_id   VARCHAR(128),
    expected       VARCHAR(64) NOT NULL,
    actual         VARCHAR(64) NOT NULL,
    difference     VARCHAR(64) NOT NULL,
    message        VARCHAR(500) NOT NULL,
    resolved       BOOLEAN NOT NULL DEFAULT FALSE,
    resolved_at    TIMESTAMPTZ,
    resolve_reason VARCHAR(500) CHECK (resolve_reason IS NULL OR char_length(btrim(resolve_reason)) BETWEEN 1 AND 500),
    created_at     TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_reconciliation_alert_tenant_id UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, run_id) REFERENCES reconciliation_run(tenant_id, id)
);

CREATE INDEX idx_reconciliation_alert_tenant_status
    ON reconciliation_alert(tenant_id, resolved, created_at DESC);
CREATE INDEX idx_reconciliation_alert_tenant_warehouse
    ON reconciliation_alert(tenant_id, warehouse_id, resolved);
