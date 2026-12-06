-- 与 PostgreSQL 0024 保持迁移版本对齐。
-- 0017 的遗留唯一约束问题仅存在于 PostgreSQL（约束名超长被截断导致 DROP 跳过）；
-- SQLite 0017 通过重建表已正确移除该约束，无需额外处理。
SELECT 1;
