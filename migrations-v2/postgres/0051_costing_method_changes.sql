-- Tenant-level costing method change requests. A change only takes effect
-- after approval, from effective_date onwards; earlier bills keep using the
-- previous method and historical cost flows are never recomputed.
CREATE TABLE costing_method_changes (
    id                UUID PRIMARY KEY,
    tenant_id         UUID NOT NULL REFERENCES tenants(id),
    target_method     VARCHAR(16) NOT NULL
        CHECK (target_method IN ('moving_average','monthly_average','fifo','specific')),
    effective_date    DATE NOT NULL,
    status            VARCHAR(16) NOT NULL
        CHECK (status IN ('pending','approved','rejected')),
    reason            VARCHAR(500) NOT NULL,
    requested_by      UUID NOT NULL,
    requested_at      TIMESTAMPTZ NOT NULL,
    decided_by        UUID,
    decided_at        TIMESTAMPTZ,
    decision_reason   VARCHAR(500),
    created_at        TIMESTAMPTZ NOT NULL,
    CONSTRAINT uq_costing_method_changes_tenant_id UNIQUE (tenant_id, id),
    CONSTRAINT fk_costing_method_changes_requester
        FOREIGN KEY (tenant_id, requested_by) REFERENCES users(tenant_id, id),
    CONSTRAINT fk_costing_method_changes_decider
        FOREIGN KEY (tenant_id, decided_by) REFERENCES users(tenant_id, id)
);

CREATE INDEX idx_costing_method_changes_tenant_status
    ON costing_method_changes(tenant_id, status, effective_date DESC, created_at DESC);

-- At most one open request per tenant keeps approval boundaries unambiguous.
CREATE UNIQUE INDEX uq_costing_method_changes_pending
    ON costing_method_changes(tenant_id)
    WHERE status = 'pending';
