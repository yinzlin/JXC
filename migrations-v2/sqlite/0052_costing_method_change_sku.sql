-- no-transaction
PRAGMA foreign_keys = OFF;
BEGIN IMMEDIATE;

-- Extend costing method changes with SKU-level overrides and cancel actions.
-- target_method becomes nullable because a cancel carries no target method.
-- SQLite cannot alter the existing CHECK/NOT NULL, so rebuild the table.
CREATE TABLE costing_method_changes_new (
    id                TEXT PRIMARY KEY,
    tenant_id         TEXT NOT NULL REFERENCES tenants(id),
    change_kind       TEXT NOT NULL DEFAULT 'request'
        CHECK (change_kind IN ('request','cancel')),
    sku_id            TEXT,
    target_method     TEXT
        CHECK (target_method IS NULL OR target_method IN ('moving_average','monthly_average','fifo','specific')),
    effective_date    TEXT NOT NULL CHECK (length(effective_date) = 10),
    status            TEXT NOT NULL
        CHECK (status IN ('pending','approved','rejected')),
    reason            TEXT NOT NULL CHECK (length(reason) <= 500),
    requested_by      TEXT NOT NULL,
    requested_at      TEXT NOT NULL,
    decided_by        TEXT,
    decided_at        TEXT,
    decision_reason   TEXT CHECK (decision_reason IS NULL OR length(decision_reason) <= 500),
    created_at        TEXT NOT NULL,
    CONSTRAINT uq_costing_method_changes_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT chk_request_has_method
        CHECK (change_kind != 'request' OR target_method IS NOT NULL),
    CONSTRAINT chk_tenant_change_not_cancel
        CHECK (sku_id IS NOT NULL OR change_kind != 'cancel'),
    FOREIGN KEY (tenant_id, requested_by) REFERENCES users(tenant_id, id),
    FOREIGN KEY (tenant_id, decided_by) REFERENCES users(tenant_id, id),
    FOREIGN KEY (tenant_id, sku_id) REFERENCES skus(tenant_id, id)
);

INSERT INTO costing_method_changes_new
    (id,tenant_id,change_kind,sku_id,target_method,effective_date,status,
     reason,requested_by,requested_at,decided_by,decided_at,decision_reason,created_at)
SELECT id,tenant_id,'request',NULL,target_method,effective_date,status,
       reason,requested_by,requested_at,decided_by,decided_at,decision_reason,created_at
FROM costing_method_changes;

DROP TABLE costing_method_changes;
ALTER TABLE costing_method_changes_new RENAME TO costing_method_changes;

CREATE INDEX idx_costing_method_changes_tenant_status
    ON costing_method_changes(tenant_id, status, effective_date DESC, created_at DESC);
CREATE INDEX idx_costing_method_changes_sku_status
    ON costing_method_changes(tenant_id, sku_id, status, effective_date DESC, created_at DESC);

-- At most one open request per (tenant, sku) scope. COALESCE maps tenant-level
-- NULL sku_id to a sentinel so SQLite's NULL-unique semantics don't weaken it.
CREATE UNIQUE INDEX uq_costing_method_changes_pending
    ON costing_method_changes(tenant_id, COALESCE(sku_id, '00000000-0000-7000-8000-000000000000'))
    WHERE status = 'pending';

COMMIT;
PRAGMA foreign_keys = ON;
