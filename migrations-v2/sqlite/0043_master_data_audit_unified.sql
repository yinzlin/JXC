-- 统一旧主数据审计：支持删除操作，并允许同一幂等批次记录多个对象。
CREATE TABLE master_data_audit_log_v2 (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    operator_user_id TEXT,
    operate_type TEXT NOT NULL CHECK (operate_type IN ('create', 'update', 'deactivate', 'activate', 'merge', 'bind', 'delete')),
    target_type TEXT NOT NULL CHECK (target_type IN ('goods', 'sku', 'product', 'product_barcode', 'product_alias', 'product_partner_link', 'price_strategy', 'product_scale_code')),
    target_id TEXT NOT NULL,
    diff_content TEXT NOT NULL CHECK (json_valid(diff_content) AND json_type(diff_content) = 'object' AND length(diff_content) <= 131072),
    idempotency_key TEXT,
    created_at TEXT NOT NULL
);

INSERT INTO master_data_audit_log_v2
    (id, tenant_id, operator_user_id, operate_type, target_type, target_id, diff_content, idempotency_key, created_at)
SELECT id, tenant_id, operator_user_id, operate_type, target_type, target_id, diff_content, idempotency_key, created_at
FROM master_data_audit_log;

DROP TRIGGER trg_master_data_audit_no_update;
DROP TRIGGER trg_master_data_audit_no_delete;
DROP INDEX uq_master_data_audit_idempotency;
DROP INDEX idx_master_data_audit_target;
DROP INDEX idx_master_data_audit_created;
DROP TABLE master_data_audit_log;
ALTER TABLE master_data_audit_log_v2 RENAME TO master_data_audit_log;

CREATE INDEX idx_master_data_audit_target
    ON master_data_audit_log(tenant_id, target_type, target_id, created_at DESC);
CREATE INDEX idx_master_data_audit_created
    ON master_data_audit_log(tenant_id, created_at DESC, id);
CREATE UNIQUE INDEX uq_master_data_audit_idempotency
    ON master_data_audit_log(tenant_id, idempotency_key, target_type, target_id)
    WHERE idempotency_key IS NOT NULL;

CREATE TRIGGER trg_master_data_audit_no_update
BEFORE UPDATE ON master_data_audit_log
BEGIN SELECT RAISE(ABORT, '主数据审计记录不可更新'); END;

CREATE TRIGGER trg_master_data_audit_no_delete
BEFORE DELETE ON master_data_audit_log
BEGIN SELECT RAISE(ABORT, '主数据审计记录不可删除'); END;
