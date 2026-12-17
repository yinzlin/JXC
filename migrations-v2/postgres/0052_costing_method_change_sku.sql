-- Extend costing method changes with SKU-level overrides and cancel actions.
DROP INDEX IF EXISTS uq_costing_method_changes_pending;

ALTER TABLE costing_method_changes
    ADD COLUMN change_kind VARCHAR(16) NOT NULL DEFAULT 'request'
        CHECK (change_kind IN ('request','cancel')),
    ADD COLUMN sku_id UUID;

ALTER TABLE costing_method_changes
    ALTER COLUMN target_method DROP NOT NULL;

ALTER TABLE costing_method_changes
    ADD CONSTRAINT chk_request_has_method
        CHECK (change_kind != 'request' OR target_method IS NOT NULL),
    ADD CONSTRAINT chk_tenant_change_not_cancel
        CHECK (sku_id IS NOT NULL OR change_kind != 'cancel'),
    ADD CONSTRAINT fk_costing_method_changes_sku
        FOREIGN KEY (tenant_id, sku_id) REFERENCES skus(tenant_id, id);

CREATE INDEX idx_costing_method_changes_sku_status
    ON costing_method_changes(tenant_id, sku_id, status, effective_date DESC, created_at DESC);

-- At most one open request per (tenant, sku) scope; COALESCE maps the
-- tenant-level NULL sku_id to a sentinel.
CREATE UNIQUE INDEX uq_costing_method_changes_pending
    ON costing_method_changes(
        tenant_id,
        COALESCE(sku_id, '00000000-0000-7000-8000-000000000000'::uuid))
    WHERE status = 'pending';
