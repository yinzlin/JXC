-- 已执行 0041 的环境通过本迁移补齐 TRUNCATE 防护。
DROP TRIGGER IF EXISTS trg_master_data_audit_no_truncate ON master_data_audit_log;

CREATE TRIGGER trg_master_data_audit_no_truncate
BEFORE TRUNCATE ON master_data_audit_log
FOR EACH STATEMENT EXECUTE FUNCTION reject_master_data_audit_mutation();
