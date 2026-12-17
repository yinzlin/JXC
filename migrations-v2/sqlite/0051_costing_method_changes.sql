-- Tenant-level costing method change requests. A change only takes effect
-- after approval, from effective_date onwards; earlier bills keep using the
-- previous method and historical cost flows are never recomputed.
CREATE TABLE costing_method_changes (
    id                TEXT PRIMARY KEY,
    tenant_id         TEXT NOT NULL REFERENCES tenants(id),
    target_method     TEXT NOT NULL
        CHECK (target_method IN ('moving_average','monthly_average','fifo','specific')),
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
    FOREIGN KEY (tenant_id, requested_by) REFERENCES users(tenant_id, id),
    FOREIGN KEY (tenant_id, decided_by) REFERENCES users(tenant_id, id)
);

CREATE INDEX idx_costing_method_changes_tenant_status
    ON costing_method_changes(tenant_id, status, effective_date DESC, created_at DESC);

-- At most one open request per tenant keeps approval boundaries unambiguous.
CREATE UNIQUE INDEX uq_costing_method_changes_pending
    ON costing_method_changes(tenant_id)
    WHERE status = 'pending';
