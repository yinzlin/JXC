import sqlite3
import uuid

db = r"E:\JXC\.dev-data\import-test.db"
conn = sqlite3.connect(db)
conn.row_factory = sqlite3.Row

# 1. 检查现有 tenants
print("=== 初始 tenants ===")
for r in conn.execute("SELECT id, name FROM tenants"):
    print(f"  {r['id']}  {r['name']}")

# 2. 插入目标租户 B（用固定 UUID 方便导入器匹配）
conn.execute(
    "INSERT INTO tenants (id, name, created_at) VALUES (?, ?, datetime('now'))",
    ("00000000-0000-0000-0000-000000000002", "测试租户B"),
)
conn.commit()

# 3. 再验证
print("\n=== 添加后 tenants ===")
for r in conn.execute("SELECT id, name FROM tenants"):
    print(f"  {r['id']}  {r['name']}")

conn.close()
print("\nOK - tenant B inserted")
