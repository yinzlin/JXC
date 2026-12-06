-- 存量库兜底修复（新库无需依赖本迁移）：
--
-- 背景：0005 建表时未显式命名 UNIQUE (tenant_id, product_id, partner_id, partner_role)，
-- PG 自动生成的名称长达 70 字节，被截断为 ..._partn_key；0017 又按完整名 DROP，
-- 被截断为 ..._partner_r，两者不相等，导致旧约束在存量库上残留，
-- 阻止同一商品/往来单位/角色保存多条别名（违反 0017 设计意图）。
--
-- 源头修复：0005 已将该约束显式命名为 uq_product_partner_links_identity，
-- 0017 按显式名精确删除。全新库执行到 0017 时旧约束即被清除，本迁移对新库为空操作。
--
-- 本迁移保留用于兼容「已按旧版 0005/0017 初始化、尚未重建」的存量库：
-- 按约束的列集合动态定位并删除残留旧约束，不依赖任何被截断的名称。
-- 对已应用源头修复的库，下面循环匹配不到约束，安全空转。

DO $$
DECLARE
    legacy_name TEXT;
BEGIN
    FOR legacy_name IN
        SELECT con.conname
        FROM pg_constraint con
        JOIN pg_class rel ON rel.oid = con.conrelid
        JOIN pg_namespace ns ON ns.oid = rel.relnamespace
        WHERE ns.nspname = current_schema()
          AND rel.relname = 'product_partner_links'
          AND con.contype = 'u'
          AND (
              SELECT array_agg(att.attname ORDER BY key.ordinality)
              FROM unnest(con.conkey) WITH ORDINALITY AS key(attnum, ordinality)
              JOIN pg_attribute att
                ON att.attrelid = con.conrelid AND att.attnum = key.attnum
          ) = ARRAY['tenant_id', 'product_id', 'partner_id', 'partner_role']::name[]
    LOOP
        EXECUTE format('ALTER TABLE product_partner_links DROP CONSTRAINT %I', legacy_name);
        RAISE NOTICE '已删除 0017 遗留的唯一约束 %', legacy_name;
    END LOOP;
END $$;
