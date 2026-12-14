-- 主数据字段级变更审计：只追加，不通过业务接口更新或删除。
CREATE TABLE master_data_audit_log (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    operator_user_id UUID,
    operate_type TEXT NOT NULL CHECK (operate_type IN ('create', 'update', 'deactivate', 'activate', 'merge', 'bind')),
    target_type TEXT NOT NULL CHECK (target_type IN ('goods', 'sku', 'product', 'product_barcode', 'product_alias', 'product_partner_link', 'price_strategy')),
    target_id UUID NOT NULL,
    diff_content JSONB NOT NULL CHECK (jsonb_typeof(diff_content) = 'object' AND length(diff_content::text) <= 131072),
    idempotency_key TEXT,
    created_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX idx_master_data_audit_target
    ON master_data_audit_log(tenant_id, target_type, target_id, created_at DESC);
CREATE INDEX idx_master_data_audit_created
    ON master_data_audit_log(tenant_id, created_at DESC, id);
CREATE UNIQUE INDEX uq_master_data_audit_idempotency
    ON master_data_audit_log(tenant_id, idempotency_key)
    WHERE idempotency_key IS NOT NULL;

CREATE OR REPLACE FUNCTION reject_master_data_audit_mutation()
RETURNS TRIGGER AS $$
BEGIN
    RAISE EXCEPTION '主数据审计记录只允许追加' USING ERRCODE = '23001';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trg_master_data_audit_no_update
BEFORE UPDATE ON master_data_audit_log
FOR EACH ROW EXECUTE FUNCTION reject_master_data_audit_mutation();

CREATE TRIGGER trg_master_data_audit_no_delete
BEFORE DELETE ON master_data_audit_log
FOR EACH ROW EXECUTE FUNCTION reject_master_data_audit_mutation();
