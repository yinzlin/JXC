-- PR1: 租户级 SKU 流水序列表。
-- 按租户独立分配 8 位自增 SKU（10000000..=99999999），
-- 与 products.sku 字段配合使用；序列永不回收。
-- PR1 阶段：表先建好但生成器仍用 Stub；PR2 上线时切到真正的行锁实现。

CREATE TABLE IF NOT EXISTS tenant_sku_seq (
    tenant_id   UUID PRIMARY KEY,
    next_no     INTEGER NOT NULL DEFAULT 10000000 CHECK (next_no >= 10000000 AND next_no <= 99999999),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

COMMENT ON TABLE  tenant_sku_seq              IS '租户内独立的 8 位 SKU 流水序列（10000000 起，首非 0）';
COMMENT ON COLUMN tenant_sku_seq.tenant_id   IS '租户ID，与 applications.tenant_id 对齐';
COMMENT ON COLUMN tenant_sku_seq.next_no     IS '下一个待分配的数字，分配后 +1 写回';
COMMENT ON COLUMN tenant_sku_seq.updated_at  IS '上次序列推进时间';

-- 现有租户初始化序列（从 10000000 起步；若已有商品 sku 数字部分超过该值，PR2 会在真正分配时自动 MAX+1）
INSERT INTO tenant_sku_seq(tenant_id, next_no, updated_at)
SELECT DISTINCT tenant_id, 10000000, NOW() FROM products
ON CONFLICT (tenant_id) DO NOTHING;
