-- 统一旧主数据审计：支持删除操作，并允许同一幂等批次记录多个对象。
ALTER TABLE master_data_audit_log
    DROP CONSTRAINT IF EXISTS master_data_audit_log_operate_type_check;

ALTER TABLE master_data_audit_log
    ADD CONSTRAINT master_data_audit_log_operate_type_check
    CHECK (operate_type IN ('create', 'update', 'deactivate', 'activate', 'merge', 'bind', 'delete'));

ALTER TABLE master_data_audit_log
    DROP CONSTRAINT IF EXISTS master_data_audit_log_target_type_check;

ALTER TABLE master_data_audit_log
    ADD CONSTRAINT master_data_audit_log_target_type_check
    CHECK (target_type IN ('goods', 'sku', 'product', 'product_barcode', 'product_alias', 'product_partner_link', 'price_strategy', 'product_scale_code'));

DROP INDEX IF EXISTS uq_master_data_audit_idempotency;

CREATE UNIQUE INDEX uq_master_data_audit_idempotency
    ON master_data_audit_log(tenant_id, idempotency_key, target_type, target_id)
    WHERE idempotency_key IS NOT NULL;
