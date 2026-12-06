-- PR1: 租户级 SKU 流水序列表（SQLite）。
-- SQLite 不支持 CHECK + DEFAULT 同表级约束、也不支持 INSERT ... ON CONFLICT(tenant_id) 多表形式，
-- 初始化序列放应用层做（PR2 的 PgSkuGenerator/SqliteSkuGenerator）。

CREATE TABLE IF NOT EXISTS tenant_sku_seq (
    tenant_id   TEXT PRIMARY KEY,
    next_no     INTEGER NOT NULL DEFAULT 10000000,
    updated_at  TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
