#![cfg(feature = "sqlite")]

use std::sync::Arc;

use jxc_application::{
    ActorContext, CatalogService, CatalogWritePort, CategoryWritePort,
    DefaultDocumentNumberGenerator, DefaultPriceStrategy, DocumentNumberGenerator,
    InventoryService, MasterDataService, MasterDataWritePort, Migrator, PriceStrategy,
    ProductUnitWritePort, PurchaseService, SalesService,
};
use jxc_contracts::*;
use jxc_domain::*;
use jxc_infrastructure::{
    SqliteCatalogWriter, SqliteGoodsRepository, SqliteInventoryWriter, SqliteMasterDataWriter,
    SqliteMigrator, SqlitePurchaseOrderWriter, SqliteRepositories, SqliteSalesOrderWriter,
};
use rust_decimal::Decimal;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn test_pool() -> sqlx::SqlitePool {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    SqliteMigrator(pool.clone()).migrate().await.unwrap();
    pool
}

async fn bootstrap(pool: &sqlx::SqlitePool) -> (TenantId, UserId) {
    let tenant_id = TenantId::new();
    let user_id = UserId::new();
    sqlx::query("INSERT INTO tenants (id, name) VALUES (?1, '目录验收租户')")
        .bind(tenant_id.to_string())
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id, tenant_id, username, password_hash, display_name, role, active, created_at, updated_at) VALUES (?1,?2,'admin','unused','管理员','admin',1,datetime('now'),datetime('now'))",
    )
    .bind(user_id.to_string())
    .bind(tenant_id.to_string())
    .execute(pool)
    .await
    .unwrap();
    (tenant_id, user_id)
}

#[allow(clippy::too_many_arguments)]
async fn create_category(
    service: &CatalogService,
    actor: ActorContext,
    kind: &str,
    code: &str,
    name: &str,
    parent_id: Option<uuid::Uuid>,
) -> CategoryDto {
    service
        .create_category(
            actor,
            CreateCategoryRequest {
                kind: kind.into(),
                parent_id,
                code: code.into(),
                name: name.into(),
                sort_order: 0,
            },
            &format!("category-create-{code}"),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn sqlite_upgrade_from_0003_preserves_legacy_data_and_tenant_foreign_keys() {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-sqlite")
        .run_to(3, &pool)
        .await
        .unwrap();
    let (tenant_id, _) = bootstrap(&pool).await;
    let tenant = tenant_id.to_string();
    let product_id = uuid::Uuid::new_v4().to_string();
    let partner_id = uuid::Uuid::new_v4().to_string();
    let warehouse_id = uuid::Uuid::new_v4().to_string();
    let purchase_id = uuid::Uuid::new_v4().to_string();
    let purchase_line_id = uuid::Uuid::new_v4().to_string();
    let sales_id = uuid::Uuid::new_v4().to_string();
    let sales_line_id = uuid::Uuid::new_v4().to_string();
    let movement_id = uuid::Uuid::new_v4().to_string();

    for (sql, values) in [
        (
            "INSERT INTO products (id, tenant_id, sku, name, unit) VALUES (?1,?2,'LEGACY-SKU','旧商品','个')",
            vec![product_id.clone(), tenant.clone()],
        ),
        (
            "INSERT INTO partners (id, tenant_id, kind, code, name) VALUES (?1,?2,'supplier','LEGACY-P','旧供应商')",
            vec![partner_id.clone(), tenant.clone()],
        ),
        (
            "INSERT INTO warehouses (id, tenant_id, code, name) VALUES (?1,?2,'LEGACY-W','旧仓库')",
            vec![warehouse_id.clone(), tenant.clone()],
        ),
        (
            "INSERT INTO purchase_orders (id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount) VALUES (?1,?2,'LEGACY-PO',?3,?4,'partially_received','20')",
            vec![
                purchase_id.clone(),
                tenant.clone(),
                partner_id.clone(),
                warehouse_id.clone(),
            ],
        ),
        (
            "INSERT INTO purchase_order_lines (id, tenant_id, order_id, product_id, quantity, received_quantity, unit_price) VALUES (?1,?2,?3,?4,'2','1','10')",
            vec![
                purchase_line_id.clone(),
                tenant.clone(),
                purchase_id,
                product_id.clone(),
            ],
        ),
        (
            "INSERT INTO sales_orders (id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount) VALUES (?1,?2,'LEGACY-SO',?3,?4,'draft','0')",
            vec![
                sales_id.clone(),
                tenant.clone(),
                partner_id.clone(),
                warehouse_id.clone(),
            ],
        ),
        (
            "INSERT INTO sales_order_lines (id, tenant_id, order_id, product_id, quantity, shipped_quantity, unit_price) VALUES (?1,?2,?3,?4,'3','0','10')",
            vec![
                sales_line_id.clone(),
                tenant.clone(),
                sales_id.clone(),
                product_id.clone(),
            ],
        ),
        (
            "INSERT INTO stock_balances (tenant_id, warehouse_id, product_id, quantity) VALUES (?1,?2,?3,'5')",
            vec![tenant.clone(), warehouse_id.clone(), product_id.clone()],
        ),
        (
            "INSERT INTO stock_movements (id, tenant_id, warehouse_id, product_id, movement_type, quantity, balance_after, reference_type, reference_id) VALUES (?1,?2,?3,?4,'purchase_receipt','5','5','purchase_order',?5)",
            vec![
                movement_id.clone(),
                tenant.clone(),
                warehouse_id.clone(),
                product_id.clone(),
                purchase_line_id.clone(),
            ],
        ),
    ] {
        let mut query = sqlx::query(sql);
        for value in values {
            query = query.bind(value);
        }
        query.execute(&pool).await.unwrap();
    }

    // 这是归档 v1 迁移链的升级测试，不经过 v2 启动代际守卫。
    sqlx::migrate!("../../migrations-sqlite")
        .run(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-sqlite")
        .run(&pool)
        .await
        .unwrap();

    let defaults: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM dictionary_entries WHERE tenant_id=?1), (SELECT COUNT(*) FROM system_settings WHERE tenant_id=?1)",
    )
    .bind(&tenant)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(defaults, (19, 5));

    for table in ["products", "purchase_orders", "sales_orders"] {
        let metadata_columns: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name='metadata'")
                .bind(table)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(metadata_columns, 0, "{table} 不应保留 metadata 列");
    }
    let restored_triggers: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND name IN ('trg_product_partner_links_role_insert', 'trg_product_partner_links_role_update')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(restored_triggers, 2);

    let unit: (String, String, i64, String) = sqlx::query_as(
        "SELECT u.name, u.factor_to_base, u.is_base, p.base_unit_id FROM products p JOIN product_units u ON u.id=p.base_unit_id WHERE p.id=?1",
    )
    .bind(&product_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(unit, ("个".into(), "1".into(), 1, product_id.clone()));
    let purchase: (String, String, String, Option<String>, String) = sqlx::query_as(
        "SELECT unit_name_snapshot, unit_factor, base_quantity, unit_id, received_base_quantity FROM purchase_order_lines WHERE id=?1",
    )
    .bind(&purchase_line_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        purchase,
        ("个".into(), "1".into(), "2".into(), None, "1".into())
    );
    let sales: (String, String, String, String) = sqlx::query_as(
        "SELECT unit_name_snapshot, unit_factor, base_quantity, shipped_base_quantity FROM sales_order_lines WHERE id=?1",
    )
    .bind(&sales_line_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(sales, ("个".into(), "1".into(), "3".into(), "0".into()));
    let movement: (String, String, String, Option<String>, String) = sqlx::query_as(
        "SELECT quantity, input_quantity, unit_factor, unit_id, unit_name_snapshot FROM stock_movements WHERE id=?1",
    )
    .bind(&movement_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        movement,
        ("5".into(), "5".into(), "1".into(), None, "个".into())
    );
    let balance: String = sqlx::query_scalar(
        "SELECT quantity FROM stock_balances WHERE tenant_id=?1 AND warehouse_id=?2 AND product_id=?3",
    )
    .bind(&tenant)
    .bind(&warehouse_id)
    .bind(&product_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(balance, "5");

    let tenant_b = TenantId::new().to_string();
    sqlx::query("INSERT INTO tenants (id, name) VALUES (?1, 'B')")
        .bind(&tenant_b)
        .execute(&pool)
        .await
        .unwrap();
    let category_id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO product_categories (id, tenant_id, code, name) VALUES (?1,?2,'B-CAT','B分类')",
    )
    .bind(&category_id)
    .bind(&tenant_b)
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        sqlx::query("UPDATE products SET category_id=?1 WHERE id=?2")
            .bind(&category_id)
            .bind(&product_id)
            .execute(&pool)
            .await
            .is_err()
    );
    let violations: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pragma_foreign_key_check")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(violations, 0);
    pool.close().await;
}

#[tokio::test]
async fn sqlite_ordered_alias_migration_preserves_history_and_drops_legacy_tables() {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-sqlite")
        .run_to(10, &pool)
        .await
        .unwrap();
    let (tenant_id, user_id) = bootstrap(&pool).await;
    let tenant = tenant_id.to_string();
    let user = user_id.to_string();
    let product_id = uuid::Uuid::new_v4().to_string();
    let partner_id = uuid::Uuid::new_v4().to_string();
    let warehouse_id = uuid::Uuid::new_v4().to_string();
    let manual_id = uuid::Uuid::new_v4().to_string();
    let history_ids = [
        uuid::Uuid::new_v4().to_string(),
        uuid::Uuid::new_v4().to_string(),
        uuid::Uuid::new_v4().to_string(),
    ];

    let mut setup = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO product_units (id, tenant_id, product_id, name, is_base) VALUES (?1,?2,?1,'个',1)")
        .bind(&product_id)
        .bind(&tenant)
        .execute(&mut *setup)
        .await
        .unwrap();
    sqlx::query("INSERT INTO products (id, tenant_id, sku, name, unit, base_unit_id) VALUES (?1,?2,'MIG-SKU','当前商品','个',?1)")
        .bind(&product_id)
        .bind(&tenant)
        .execute(&mut *setup)
        .await
        .unwrap();
    setup.commit().await.unwrap();
    sqlx::query("INSERT INTO partners (id, tenant_id, kind, code, name, is_supplier) VALUES (?1,?2,'supplier','MIG-P','当前供应商',1)")
        .bind(&partner_id)
        .bind(&tenant)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id, tenant_id, code, name) VALUES (?1,?2,'MIG-W','当前仓库')",
    )
    .bind(&warehouse_id)
    .bind(&tenant)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO product_aliases (id, tenant_id, owner_id, name, created_at, updated_at) VALUES (?1,?2,?3,'手工别名','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z')")
        .bind(&manual_id)
        .bind(&tenant)
        .bind(&product_id)
        .execute(&pool)
        .await
        .unwrap();
    for (index, id) in history_ids.iter().enumerate() {
        let old_name = if index == 1 {
            "中间名称"
        } else {
            "旧商品"
        };
        let changed_at = format!("2026-01-0{}T00:00:00Z", index + 2);
        sqlx::query("INSERT INTO product_name_history (id, tenant_id, owner_id, old_name, changed_at, changed_by, reason) VALUES (?1,?2,?3,?4,?5,?6,'迁移原因')")
            .bind(id)
            .bind(&tenant)
            .bind(&product_id)
            .bind(old_name)
            .bind(changed_at)
            .bind(&user)
            .execute(&pool)
            .await
            .unwrap();
    }
    let partner_history_id = uuid::Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO partner_name_history (id, tenant_id, owner_id, old_name, changed_at) VALUES (?1,?2,?3,'旧供应商','2026-01-02T00:00:00Z')")
        .bind(&partner_history_id)
        .bind(&tenant)
        .bind(&partner_id)
        .execute(&pool)
        .await
        .unwrap();
    let warehouse_history_id = uuid::Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO warehouse_name_history (id, tenant_id, owner_id, old_name, changed_at) VALUES (?1,?2,?3,'旧仓库','2026-01-02T00:00:00Z')")
        .bind(&warehouse_history_id)
        .bind(&tenant)
        .bind(&warehouse_id)
        .execute(&pool)
        .await
        .unwrap();

    // 这是归档 v1 迁移链的升级测试，不经过 v2 启动代际守卫。
    sqlx::migrate!("../../migrations-sqlite")
        .run(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-sqlite")
        .run(&pool)
        .await
        .unwrap();

    type MigratedAlias = (
        String,
        String,
        i64,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<MigratedAlias> = sqlx::query_as(
        "SELECT id, name, sort_order, source, historical_changed_at, changed_by, reason FROM product_aliases ORDER BY sort_order",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows[0],
        (
            manual_id,
            "手工别名".into(),
            1,
            "manual".into(),
            None,
            None,
            None
        )
    );
    assert_eq!(rows[1].0, history_ids[0]);
    assert_eq!(rows[1].1, "旧商品");
    assert_eq!(rows[1].2, 2);
    assert_eq!(rows[1].3, "rename");
    assert_eq!(rows[1].4.as_deref(), Some("2026-01-02T00:00:00Z"));
    assert_eq!(rows[1].5.as_deref(), Some(user.as_str()));
    assert_eq!(rows[1].6.as_deref(), Some("迁移原因"));
    assert_eq!(rows[3].1, "旧商品");
    assert_eq!(rows[3].2, 4);

    let legacy_tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('product_name_history','partner_name_history','warehouse_name_history')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(legacy_tables, 0);
    let partner_alias: (String, String, i64) =
        sqlx::query_as("SELECT id, name, sort_order FROM partner_aliases")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(partner_alias, (partner_history_id, "旧供应商".into(), 1));
    let warehouse_alias: (String, String, i64) =
        sqlx::query_as("SELECT id, name, sort_order FROM warehouse_aliases")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(warehouse_alias, (warehouse_history_id, "旧仓库".into(), 1));
    assert!(
        sqlx::query("UPDATE product_aliases SET name='篡改' WHERE id=?1")
            .bind(&history_ids[0])
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM product_aliases WHERE id=?1")
            .bind(&history_ids[0])
            .execute(&pool)
            .await
            .is_err()
    );
    let violations: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pragma_foreign_key_check")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(violations, 0);
    pool.close().await;
}

async fn create_writer_category(
    writer: &SqliteCatalogWriter,
    tenant_id: TenantId,
    kind: CategoryKind,
    parent_id: Option<CategoryId>,
    code: &str,
) -> Category {
    let category = Category::new(tenant_id, kind, parent_id, code.into(), code.into(), 0).unwrap();
    CategoryWritePort::create(writer, &category, &format!("writer-category-{code}"))
        .await
        .unwrap()
}

fn sibling_ids(categories: &[Category]) -> Vec<CategoryId> {
    let mut siblings: Vec<_> = categories
        .iter()
        .filter(|category| category.parent_id.is_none())
        .collect();
    siblings.sort_by(|left, right| {
        left.sort_order
            .cmp(&right.sort_order)
            .then_with(|| left.code.cmp(&right.code))
            .then_with(|| left.id.as_uuid().cmp(&right.id.as_uuid()))
    });
    siblings.into_iter().map(|category| category.id).collect()
}

#[tokio::test]
async fn sqlite_category_delete_guards_children_and_replays_idempotently() {
    let pool = test_pool().await;
    let (tenant_id, _) = bootstrap(&pool).await;
    let writer = SqliteCatalogWriter::new(pool.clone());
    let root =
        create_writer_category(&writer, tenant_id, CategoryKind::Product, None, "ROOT").await;
    let child = create_writer_category(
        &writer,
        tenant_id,
        CategoryKind::Product,
        Some(root.id),
        "CHILD",
    )
    .await;

    assert!(
        writer
            .delete(tenant_id, CategoryKind::Product, root.id, "delete-root")
            .await
            .is_err()
    );
    writer
        .delete(tenant_id, CategoryKind::Product, child.id, "delete-child")
        .await
        .unwrap();
    writer
        .delete(tenant_id, CategoryKind::Product, child.id, "delete-child")
        .await
        .unwrap();
    writer
        .delete(tenant_id, CategoryKind::Product, root.id, "delete-root")
        .await
        .unwrap();
    writer
        .delete(tenant_id, CategoryKind::Product, root.id, "delete-root")
        .await
        .unwrap();

    let remaining: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM product_categories WHERE tenant_id=?1")
            .bind(tenant_id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(remaining, 0);
    pool.close().await;
}

#[tokio::test]
async fn sqlite_category_delete_rejects_references_for_all_master_data_kinds() {
    let pool = test_pool().await;
    let (tenant_id, user_id) = bootstrap(&pool).await;
    let writer = SqliteCatalogWriter::new(pool.clone());
    let product_category =
        create_writer_category(&writer, tenant_id, CategoryKind::Product, None, "PRODUCT").await;
    let product = Product::new_with_category(
        tenant_id,
        "REFERENCE-SKU".into(),
        "被引用商品".into(),
        None,
        "个".into(),
        Some(product_category.id),
    )
    .unwrap();
    SqliteMasterDataWriter::new(pool.clone())
        .create_product(&product, user_id, "reference-product")
        .await
        .unwrap();
    assert!(
        writer
            .delete(
                tenant_id,
                CategoryKind::Product,
                product_category.id,
                "delete-product-category"
            )
            .await
            .is_err()
    );

    let warehouse_category = create_writer_category(
        &writer,
        tenant_id,
        CategoryKind::Warehouse,
        None,
        "WAREHOUSE",
    )
    .await;
    sqlx::query("INSERT INTO warehouses (id, tenant_id, code, name, category_id) VALUES (?1,?2,'REFERENCE-W','被引用仓库',?3)")
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(tenant_id.to_string())
        .bind(warehouse_category.id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        writer
            .delete(
                tenant_id,
                CategoryKind::Warehouse,
                warehouse_category.id,
                "delete-warehouse-category"
            )
            .await
            .is_err()
    );

    let partner_category =
        create_writer_category(&writer, tenant_id, CategoryKind::Partner, None, "PARTNER").await;
    sqlx::query("INSERT INTO partners (id, tenant_id, kind, code, name, category_id, is_supplier) VALUES (?1,?2,'supplier','REFERENCE-P','被引用供应商',?3,1)")
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(tenant_id.to_string())
        .bind(partner_category.id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        writer
            .delete(
                tenant_id,
                CategoryKind::Partner,
                partner_category.id,
                "delete-partner-category"
            )
            .await
            .is_err()
    );
    pool.close().await;
}

#[tokio::test]
async fn sqlite_category_reorder_validates_adjacency_scope_and_idempotent_replay() {
    let pool = test_pool().await;
    let (tenant_id, _) = bootstrap(&pool).await;
    let other_tenant_id = TenantId::new();
    sqlx::query("INSERT INTO tenants (id, name) VALUES (?1, '其他租户')")
        .bind(other_tenant_id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let writer = SqliteCatalogWriter::new(pool.clone());
    let first = create_writer_category(&writer, tenant_id, CategoryKind::Product, None, "A").await;
    let second = create_writer_category(&writer, tenant_id, CategoryKind::Product, None, "B").await;
    let third = create_writer_category(&writer, tenant_id, CategoryKind::Product, None, "C").await;
    let fourth = create_writer_category(&writer, tenant_id, CategoryKind::Product, None, "D").await;
    let first_child = create_writer_category(
        &writer,
        tenant_id,
        CategoryKind::Product,
        Some(first.id),
        "A-CHILD",
    )
    .await;
    let third_child = create_writer_category(
        &writer,
        tenant_id,
        CategoryKind::Product,
        Some(third.id),
        "C-CHILD",
    )
    .await;
    let other = create_writer_category(
        &writer,
        other_tenant_id,
        CategoryKind::Product,
        None,
        "OTHER",
    )
    .await;

    assert!(
        writer
            .reorder(
                tenant_id,
                CategoryKind::Product,
                first.id,
                fourth.id,
                "non-adjacent"
            )
            .await
            .is_err()
    );
    assert!(
        writer
            .reorder(
                tenant_id,
                CategoryKind::Product,
                first_child.id,
                third_child.id,
                "cross-parent"
            )
            .await
            .is_err()
    );
    assert!(
        writer
            .reorder(
                tenant_id,
                CategoryKind::Product,
                first.id,
                other.id,
                "cross-tenant"
            )
            .await
            .is_err()
    );

    let reordered = writer
        .reorder(
            tenant_id,
            CategoryKind::Product,
            second.id,
            first.id,
            "move-b-up",
        )
        .await
        .unwrap();
    let expected = vec![second.id, first.id, third.id, fourth.id];
    assert_eq!(sibling_ids(&reordered), expected);
    assert_eq!(
        reordered
            .iter()
            .find(|item| item.id == second.id)
            .unwrap()
            .sort_order,
        0
    );
    assert_eq!(
        reordered
            .iter()
            .find(|item| item.id == first.id)
            .unwrap()
            .sort_order,
        10
    );

    let replayed = writer
        .reorder(
            tenant_id,
            CategoryKind::Product,
            second.id,
            first.id,
            "move-b-up",
        )
        .await
        .unwrap();
    assert_eq!(sibling_ids(&replayed), expected);
    let unchanged: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM product_categories WHERE tenant_id=?1 AND parent_id IS NULL",
    )
    .bind(tenant_id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(unchanged, 4);
    pool.close().await;
}

#[tokio::test]
async fn sqlite_concurrent_create_replays_return_persisted_entities() {
    let pool = test_pool().await;
    let (tenant_id, user_id) = bootstrap(&pool).await;
    let catalog_writer = SqliteCatalogWriter::new(pool.clone());
    let master_writer = SqliteMasterDataWriter::new(pool.clone());
    let category_a = Category::new(
        tenant_id,
        CategoryKind::Product,
        None,
        "CONCURRENT".into(),
        "并发分类".into(),
        0,
    )
    .unwrap();
    let category_b = Category::new(
        tenant_id,
        CategoryKind::Product,
        None,
        "CONCURRENT".into(),
        "并发分类".into(),
        0,
    )
    .unwrap();
    let (left, right) = tokio::join!(
        CategoryWritePort::create(&catalog_writer, &category_a, "concurrent-category"),
        CategoryWritePort::create(&catalog_writer, &category_b, "concurrent-category")
    );
    let left = left.unwrap();
    let right = right.unwrap();
    assert_eq!(left.id, right.id);
    assert_eq!(left.id, category_a.id);

    let make_product = || {
        Product::new(
            tenant_id,
            "SKU-CONCURRENT".into(),
            "并发商品".into(),
            None,
            "件".into(),
        )
        .unwrap()
    };
    let product_a = make_product();
    let product_b = make_product();
    let (left, right) = tokio::join!(
        master_writer.create_product(&product_a, user_id, "concurrent-product"),
        master_writer.create_product(&product_b, user_id, "concurrent-product")
    );
    let left = left.unwrap();
    let right = right.unwrap();
    assert_eq!(left.id, right.id);
    assert_eq!(left.id, product_a.id);

    let unit_a = ProductUnit::new(
        tenant_id,
        product_a.id,
        "箱".into(),
        Decimal::from(12),
        false,
    )
    .unwrap();
    let unit_b = ProductUnit::new(
        tenant_id,
        product_a.id,
        "箱".into(),
        Decimal::from(12),
        false,
    )
    .unwrap();
    let (left, right) = tokio::join!(
        ProductUnitWritePort::create(&catalog_writer, &unit_a, "concurrent-unit"),
        ProductUnitWritePort::create(&catalog_writer, &unit_b, "concurrent-unit")
    );
    let left = left.unwrap();
    let right = right.unwrap();
    assert_eq!(left.id, right.id);
    assert_eq!(left.id, unit_a.id);

    let product_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM products WHERE tenant_id=?1")
        .bind(tenant_id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
    let unit_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM product_units WHERE tenant_id=?1")
            .bind(tenant_id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(product_count, 1);
    assert_eq!(unit_count, 2);
    pool.close().await;
}

#[tokio::test]
async fn sqlite_category_update_rechecks_latest_tree_and_replays_current_entity() {
    let pool = test_pool().await;
    let (tenant_id, _) = bootstrap(&pool).await;
    let writer = SqliteCatalogWriter::new(pool.clone());
    let root =
        create_writer_category(&writer, tenant_id, CategoryKind::Product, None, "ROOT").await;
    let other =
        create_writer_category(&writer, tenant_id, CategoryKind::Product, None, "OTHER").await;
    let child = create_writer_category(
        &writer,
        tenant_id,
        CategoryKind::Product,
        Some(root.id),
        "CHILD",
    )
    .await;

    let mut moved_child = child.clone();
    moved_child
        .update(Some(other.id), child.name.clone(), child.sort_order, true)
        .unwrap();
    CategoryWritePort::update(&writer, &moved_child, "move-child")
        .await
        .unwrap();
    let mut moved_other = other.clone();
    moved_other
        .update(Some(root.id), other.name.clone(), other.sort_order, true)
        .unwrap();
    CategoryWritePort::update(&writer, &moved_other, "move-other-under-root")
        .await
        .unwrap();

    let mut stale_root = root.clone();
    stale_root
        .update(Some(child.id), "过期快照".into(), 0, true)
        .unwrap();
    assert!(
        CategoryWritePort::update(&writer, &stale_root, "create-cycle")
            .await
            .is_err()
    );

    let mut replay = moved_child;
    replay
        .update(Some(root.id), "不应写入".into(), 0, false)
        .unwrap();
    let replayed = CategoryWritePort::update(&writer, &replay, "move-child")
        .await
        .unwrap();
    assert_eq!(replayed.parent_id, Some(other.id));
    assert_eq!(replayed.name, "CHILD");
    assert!(replayed.active);
    pool.close().await;
}

#[tokio::test]
async fn sqlite_catalog_multi_unit_orders_stock_and_naming_end_to_end() {
    let pool = test_pool().await;
    let (tenant_id, user_id) = bootstrap(&pool).await;
    let actor = ActorContext {
        user_id,
        tenant_id,
        role: Role::Admin,
    };
    let repositories = SqliteRepositories::new(pool.clone());
    let products = repositories.product_repository();
    let warehouses = repositories.warehouse_repository();
    let partners = repositories.partner_repository();
    let catalog_repository = repositories.catalog_repository();

    let master_writer: Arc<dyn MasterDataWritePort> =
        Arc::new(SqliteMasterDataWriter::new(pool.clone()));
    let catalog_writer: Arc<dyn CatalogWritePort> =
        Arc::new(SqliteCatalogWriter::new(pool.clone()));
    let master_data = MasterDataService::new(
        products.clone(),
        warehouses.clone(),
        partners.clone(),
        catalog_repository.clone(),
        master_writer,
    );
    let catalog = CatalogService::new(
        catalog_repository.clone(),
        catalog_writer,
        products.clone(),
        partners.clone(),
        warehouses.clone(),
    );
    let numbers: Arc<dyn DocumentNumberGenerator> = Arc::new(DefaultDocumentNumberGenerator);
    let pricing: Arc<dyn PriceStrategy> = Arc::new(DefaultPriceStrategy);
    let purchase = PurchaseService::new(
        repositories.purchase_order_repository(),
        partners.clone(),
        warehouses.clone(),
        products.clone(),
        Arc::new(SqlitePurchaseOrderWriter::new(pool.clone())),
        numbers.clone(),
        pricing.clone(),
        catalog_repository.clone(),
    );
    let sales = SalesService::new(
        repositories.sales_order_repository(),
        partners.clone(),
        warehouses.clone(),
        products.clone(),
        Arc::new(SqliteSalesOrderWriter::new(pool.clone())),
        numbers,
        pricing,
        catalog_repository.clone(),
    );
    let inventory = InventoryService::new(
        repositories.stock_repository(),
        Arc::new(SqliteInventoryWriter::new(pool.clone())),
        Arc::new(jxc_infrastructure::SqliteWarehouseScopeRepository::new(
            pool.clone(),
        )),
    );

    let product_root =
        create_category(&catalog, actor, "product", "ROOT", "商品根分类", None).await;
    let product_root_replay =
        create_category(&catalog, actor, "product", "ROOT", "商品根分类", None).await;
    assert_eq!(product_root.id, product_root_replay.id);
    let product_child = create_category(
        &catalog,
        actor,
        "product",
        "DRINK",
        "饮料",
        Some(product_root.id),
    )
    .await;
    let partner_category = create_category(&catalog, actor, "partner", "TRADE", "商贸", None).await;
    let warehouse_category =
        create_category(&catalog, actor, "warehouse", "MAIN", "主仓", None).await;

    assert!(
        catalog
            .create_category(
                actor,
                CreateCategoryRequest {
                    kind: "product".into(),
                    parent_id: Some(partner_category.id),
                    code: "WRONG-KIND".into(),
                    name: "跨类型父分类".into(),
                    sort_order: 0,
                },
                "category-cross-kind",
            )
            .await
            .is_err()
    );
    assert!(
        catalog
            .update_category(
                actor,
                CategoryKind::Product,
                product_root.id.into(),
                UpdateCategoryRequest {
                    parent_id: Some(product_child.id),
                    name: product_root.name.clone(),
                    sort_order: 0,
                    active: true,
                },
                "category-cycle",
            )
            .await
            .is_err()
    );

    let mut depth_parent = product_child.id;
    for depth in 3..=16 {
        let category = create_category(
            &catalog,
            actor,
            "product",
            &format!("DEPTH-{depth}"),
            &format!("第 {depth} 层"),
            Some(depth_parent),
        )
        .await;
        depth_parent = category.id;
    }
    assert!(
        catalog
            .create_category(
                actor,
                CreateCategoryRequest {
                    kind: "product".into(),
                    parent_id: Some(depth_parent),
                    code: "DEPTH-17".into(),
                    name: "第 17 层".into(),
                    sort_order: 0,
                },
                "category-depth-17",
            )
            .await
            .is_err()
    );

    let product_request = CreateProductRequest {
        sku: "SKU-COLA".into(),
        name: "可乐".into(),
        specification: Some("330ml".into()),
        unit: "瓶".into(),

        category_id: Some(product_child.id),
        attributes: Default::default(),
        image_url: None,
        create_shared_goods: false,
    };
    let product = master_data
        .create_product(actor, product_request.clone(), "product-create-cola")
        .await
        .unwrap();
    let product_replay = master_data
        .create_product(actor, product_request, "product-create-cola")
        .await
        .unwrap();
    assert_eq!(product.id, product_replay.id);
    let units = catalog.list_units(actor, product.id.into()).await.unwrap();
    assert_eq!(units.len(), 1);
    assert_eq!(units[0].id, product.base_unit_id);
    assert!(units[0].is_base);
    assert_eq!(units[0].factor_to_base, Decimal::ONE);

    let box_unit = catalog
        .create_unit(
            actor,
            product.id.into(),
            CreateProductUnitRequest {
                name: "箱".into(),
                factor_to_base: Decimal::from(12),
            },
            "unit-create-box",
        )
        .await
        .unwrap();
    assert!(
        catalog
            .create_unit(
                actor,
                product.id.into(),
                CreateProductUnitRequest {
                    name: "箱".into(),
                    factor_to_base: Decimal::from(24),
                },
                "unit-duplicate-box",
            )
            .await
            .is_err()
    );
    assert!(
        catalog
            .create_unit(
                actor,
                product.id.into(),
                CreateProductUnitRequest {
                    name: "零换算率".into(),
                    factor_to_base: Decimal::ZERO,
                },
                "unit-zero-factor",
            )
            .await
            .is_err()
    );
    assert!(
        catalog
            .update_unit(
                actor,
                product.id.into(),
                product.base_unit_id.into(),
                UpdateProductUnitRequest {
                    name: "瓶".into(),
                    factor_to_base: Decimal::ONE,
                    active: false,
                },
                "unit-disable-base",
            )
            .await
            .is_err()
    );

    let direct = master_data
        .list_products(
            actor,
            None,
            Some(product_root.id.into()),
            false,
            Some(20),
            Some(0),
        )
        .await
        .unwrap();
    assert_eq!(direct.total, 0);
    let descendants = master_data
        .list_products(
            actor,
            None,
            Some(product_root.id.into()),
            true,
            Some(20),
            Some(0),
        )
        .await
        .unwrap();
    assert_eq!(descendants.total, 1);

    catalog
        .update_category(
            actor,
            CategoryKind::Product,
            product_child.id.into(),
            UpdateCategoryRequest {
                parent_id: product_child.parent_id,
                name: product_child.name.clone(),
                sort_order: product_child.sort_order,
                active: false,
            },
            "category-disable-referenced",
        )
        .await
        .unwrap();
    let retained = master_data
        .update_product(
            actor,
            product.id.into(),
            UpdateProductRequest {
                name: product.name.clone(),
                specification: Some("保留停用分类引用".into()),
                unit: product.unit.clone(),
                active: true,

                category_id: product.category_id,
                attributes: Some(product.attributes.clone()),
                image_url: None,
                sync_to_goods: false,
                sync_goods_fields: None,
            },
            "product-retain-inactive-category",
        )
        .await
        .unwrap();
    assert_eq!(retained.category_id, Some(product_child.id));
    assert!(
        master_data
            .create_product(
                actor,
                CreateProductRequest {
                    sku: "SKU-INACTIVE-CATEGORY".into(),
                    name: "不可选停用分类".into(),
                    specification: None,
                    unit: "个".into(),

                    category_id: Some(product_child.id),
                    attributes: Default::default(),
                    image_url: None,
                    create_shared_goods: false,
                },
                "product-reject-inactive-category",
            )
            .await
            .is_err()
    );
    catalog
        .update_category(
            actor,
            CategoryKind::Product,
            product_child.id.into(),
            UpdateCategoryRequest {
                parent_id: product_child.parent_id,
                name: product_child.name.clone(),
                sort_order: product_child.sort_order,
                active: true,
            },
            "category-enable-referenced",
        )
        .await
        .unwrap();

    let partner = master_data
        .create_partner(
            actor,
            CreatePartnerRequest {
                kind: "supplier".into(),
                roles: Some(vec!["supplier".into(), "customer".into()]),
                category_id: Some(partner_category.id),
                code: "P001".into(),
                name: "示例商贸".into(),
                contact_name: Some("张三".into()),
                phone: Some("13800000000".into()),
                attributes: Default::default(),
            },
            "partner-create-dual",
        )
        .await
        .unwrap();
    assert_eq!(partner.roles, vec!["customer", "supplier"]);
    let warehouse = master_data
        .create_warehouse(
            actor,
            CreateWarehouseRequest {
                code: "WH001".into(),
                name: "主仓库".into(),
                address: Some("一层".into()),
                category_id: Some(warehouse_category.id),
                attributes: Default::default(),
            },
            "warehouse-create-main",
        )
        .await
        .unwrap();

    let supplier_link = catalog
        .create_product_partner_link(
            actor,
            CreateProductPartnerLinkRequest {
                product_id: product.id,
                partner_id: Some(partner.id),
                partner_role: "supplier".into(),
                product_name: Some("供应商可乐".into()),
                product_code: Some("SUP-COLA".into()),
            },
            "link-create-supplier",
        )
        .await
        .unwrap();
    let customer_link = catalog
        .create_product_partner_link(
            actor,
            CreateProductPartnerLinkRequest {
                product_id: product.id,
                partner_id: Some(partner.id),
                partner_role: "customer".into(),
                product_name: Some("客户可乐".into()),
                product_code: Some("CUS-COLA".into()),
            },
            "link-create-customer",
        )
        .await
        .unwrap();
    assert_ne!(supplier_link.id, customer_link.id);
    let links = catalog
        .list_product_partner_links(
            actor,
            Some(product.id.into()),
            Some(partner.id.into()),
            None,
            Some(20),
            Some(0),
        )
        .await
        .unwrap();
    assert_eq!(links.total, 2);

    let updated_link = catalog
        .update_product_partner_link(
            actor,
            customer_link.id.into(),
            UpdateProductPartnerLinkRequest {
                product_id: product.id,
                partner_id: Some(partner.id),
                partner_role: "customer".into(),
                product_name: Some("客户可乐".into()),
                product_code: Some("CUS-COLA-V2".into()),
                active: true,
            },
            "link-update-customer-by-id",
        )
        .await
        .unwrap();
    assert_eq!(updated_link.id, customer_link.id);
    assert_eq!(updated_link.product_code.as_deref(), Some("CUS-COLA-V2"));
    assert!(
        catalog
            .update_product_partner_link(
                actor,
                supplier_link.id.into(),
                UpdateProductPartnerLinkRequest {
                    product_id: product.id,
                    partner_id: Some(partner.id),
                    partner_role: "customer".into(),
                    product_name: None,
                    product_code: None,
                    active: true,
                },
                "link-update-identity-mismatch",
            )
            .await
            .is_err()
    );

    // Legacy orders now post through the v2 batch ledger, which requires an
    // explicit product→SKU binding created on the v2 goods/sku tables.
    let goods_repo = SqliteGoodsRepository::new(pool.clone());
    let goods = Goods::new(
        tenant_id,
        "G-COLA",
        "可乐",
        None,
        "瓶",
        None,
        GoodsFlags {
            track_inventory: true,
            ..GoodsFlags::default()
        },
    )
    .unwrap();
    goods_repo.create_goods(&goods).await.unwrap();
    let bound_sku = Sku::new(
        tenant_id,
        goods.id,
        "SKU-COLA-BASE",
        "瓶",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    goods_repo.create_sku(&bound_sku).await.unwrap();
    goods_repo
        .bind_product_sku(
            tenant_id,
            ProductId::from_uuid(product.id),
            bound_sku.id,
            chrono::Utc::now(),
        )
        .await
        .unwrap();

    let purchase_request = CreatePurchaseOrderRequest {
        supplier_id: partner.id,
        warehouse_id: warehouse.id,
        lines: vec![OrderLineRequest {
            product_id: product.id,
            quantity: Decimal::from(2),
            unit_price: Decimal::from(30),
            unit_id: Some(box_unit.id),
        }],
    };
    let purchase_order = purchase
        .create(actor, purchase_request.clone(), "purchase-create-boxes")
        .await
        .unwrap();
    let purchase_replay = purchase
        .create(actor, purchase_request, "purchase-create-boxes")
        .await
        .unwrap();
    assert_eq!(purchase_order.id, purchase_replay.id);
    let purchase_line = &purchase_order.lines[0];
    assert_eq!(purchase_line.quantity, Decimal::from(2));
    assert_eq!(purchase_line.unit_name_snapshot, "箱");
    assert_eq!(purchase_line.unit_factor, Decimal::from(12));
    assert_eq!(purchase_line.base_quantity, Decimal::from(24));
    assert_eq!(
        purchase_line.partner_product_name.as_deref(),
        Some("供应商可乐")
    );
    assert_eq!(
        purchase_line.partner_product_code.as_deref(),
        Some("SUP-COLA")
    );
    assert_eq!(purchase_order.total_amount, Decimal::from(60));

    let submitted = purchase
        .submit(actor, purchase_order.id.into(), "purchase-submit-boxes")
        .await
        .unwrap();
    let submitted_replay = purchase
        .submit(actor, purchase_order.id.into(), "purchase-submit-boxes")
        .await
        .unwrap();
    assert_eq!(submitted.status, "submitted");
    assert_eq!(submitted.status, submitted_replay.status);
    let receipt_request = ReceivePurchaseRequest {
        lines: vec![ReceiptLineRequest {
            line_id: purchase_line.id,
            quantity: Decimal::from(1),
        }],
    };
    let received = purchase
        .receive(
            actor,
            purchase_order.id.into(),
            receipt_request.clone(),
            "purchase-receive-one-box",
        )
        .await
        .unwrap();
    let received_replay = purchase
        .receive(
            actor,
            purchase_order.id.into(),
            receipt_request,
            "purchase-receive-one-box",
        )
        .await
        .unwrap();
    assert_eq!(received.lines[0].received_quantity, Decimal::from(1));
    assert_eq!(received_replay.lines[0].received_quantity, Decimal::from(1));
    assert_eq!(received.lines[0].received_base_quantity, Decimal::from(12));

    catalog
        .update_unit(
            actor,
            product.id.into(),
            box_unit.id.into(),
            UpdateProductUnitRequest {
                name: "箱".into(),
                factor_to_base: Decimal::from(24),
                active: true,
            },
            "unit-update-box-factor",
        )
        .await
        .unwrap();
    let stored_purchase = purchase.get(actor, purchase_order.id.into()).await.unwrap();
    assert_eq!(stored_purchase.lines[0].unit_factor, Decimal::from(12));
    assert_eq!(stored_purchase.lines[0].base_quantity, Decimal::from(24));

    let sales_request = CreateSalesOrderRequest {
        customer_id: partner.id,
        warehouse_id: warehouse.id,
        lines: vec![OrderLineRequest {
            product_id: product.id,
            quantity: Decimal::from(1),
            unit_price: Decimal::from(40),
            unit_id: Some(box_unit.id),
        }],
    };
    let sales_order = sales
        .create(actor, sales_request.clone(), "sales-create-box")
        .await
        .unwrap();
    let sales_replay = sales
        .create(actor, sales_request, "sales-create-box")
        .await
        .unwrap();
    assert_eq!(sales_order.id, sales_replay.id);
    let sales_line = &sales_order.lines[0];
    assert_eq!(sales_line.unit_factor, Decimal::from(24));
    assert_eq!(sales_line.base_quantity, Decimal::from(24));
    assert_eq!(sales_line.partner_product_name.as_deref(), Some("客户可乐"));
    assert_eq!(
        sales_line.partner_product_code.as_deref(),
        Some("CUS-COLA-V2")
    );
    assert_eq!(sales_order.total_amount, Decimal::from(40));
    let submitted = sales
        .submit(actor, sales_order.id.into(), "sales-submit-box")
        .await
        .unwrap();
    let submitted_replay = sales
        .submit(actor, sales_order.id.into(), "sales-submit-box")
        .await
        .unwrap();
    assert_eq!(submitted.status, "submitted");
    assert_eq!(submitted.status, submitted_replay.status);
    let shipment_request = ShipSalesRequest {
        lines: vec![ShipmentLineRequest {
            line_id: sales_line.id,
            quantity: Decimal::new(5, 1),
        }],
    };
    let shipped = sales
        .ship(
            actor,
            sales_order.id.into(),
            shipment_request.clone(),
            "sales-ship-half-box",
        )
        .await
        .unwrap();
    let shipped_replay = sales
        .ship(
            actor,
            sales_order.id.into(),
            shipment_request,
            "sales-ship-half-box",
        )
        .await
        .unwrap();
    assert_eq!(shipped.lines[0].shipped_base_quantity, Decimal::from(12));
    assert_eq!(
        shipped_replay.lines[0].shipped_base_quantity,
        Decimal::from(12)
    );

    let adjustment_request = AdjustStockRequest {
        warehouse_id: warehouse.id,
        product_id: product.id,
        quantity: Decimal::new(5, 1),
        unit_id: Some(box_unit.id),
        note: Some("手工入库半箱".into()),
    };
    let adjusted = inventory
        .adjust(actor, adjustment_request.clone(), "stock-adjust-half-box")
        .await
        .unwrap();
    let adjusted_replay = inventory
        .adjust(actor, adjustment_request, "stock-adjust-half-box")
        .await
        .unwrap();
    assert_eq!(adjusted.quantity, Decimal::from(12));
    assert_eq!(adjusted_replay.quantity, Decimal::from(12));
    let adjusted = inventory
        .adjust(
            actor,
            AdjustStockRequest {
                warehouse_id: warehouse.id,
                product_id: product.id,
                quantity: Decimal::from(-1),
                unit_id: None,
                note: Some("旧请求按基准单位出库".into()),
            },
            "stock-adjust-one-bottle-legacy",
        )
        .await
        .unwrap();
    assert_eq!(adjusted.quantity, Decimal::from(11));

    let movements = inventory
        .list_movements(
            actor,
            Some(warehouse.id.into()),
            Some(product.id.into()),
            Some(20),
            Some(0),
        )
        .await
        .unwrap();
    assert_eq!(movements.total, 2, "收货/发货不再写旧 stock_movements");
    let legacy_adjustment = movements
        .items
        .iter()
        .find(|movement| movement.reference_id == "stock-adjust-one-bottle-legacy")
        .unwrap();
    assert_eq!(legacy_adjustment.quantity, Decimal::from(1));
    assert_eq!(legacy_adjustment.unit_factor, Decimal::ONE);

    // The v2 batch ledger now carries the legacy receipt and shipment,
    // each linked back to its unified bill.
    let flow_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_flows \
         WHERE tenant_id=?1 AND sku_id=?2 AND bill_id IS NOT NULL",
    )
    .bind(tenant_id.to_string())
    .bind(bound_sku.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(flow_count, 2);
    let stock_qty: i64 =
        sqlx::query_scalar("SELECT qty FROM stocks WHERE tenant_id=?1 AND sku_id=?2")
            .bind(tenant_id.to_string())
            .bind(bound_sku.id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stock_qty, 0, "入库 12 基准单位后出库 12 基准单位");
    let bill_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_bills \
         WHERE tenant_id=?1 AND legacy_order_id IN (?2,?3)",
    )
    .bind(tenant_id.to_string())
    .bind(purchase_order.id.to_string())
    .bind(sales_order.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bill_count, 2);

    let legacy_order = purchase
        .create(
            actor,
            CreatePurchaseOrderRequest {
                supplier_id: partner.id,
                warehouse_id: warehouse.id,
                lines: vec![OrderLineRequest {
                    product_id: product.id,
                    quantity: Decimal::from(3),
                    unit_price: Decimal::from(10),
                    unit_id: None,
                }],
            },
            "purchase-create-legacy-unit",
        )
        .await
        .unwrap();
    assert_eq!(legacy_order.lines[0].unit_id, Some(product.base_unit_id));
    assert_eq!(legacy_order.lines[0].unit_factor, Decimal::ONE);
    assert_eq!(legacy_order.lines[0].base_quantity, Decimal::from(3));

    catalog
        .update_category(
            actor,
            CategoryKind::Product,
            product_child.id.into(),
            UpdateCategoryRequest {
                parent_id: Some(product_root.id),
                name: product_child.name.clone(),
                sort_order: 0,
                active: false,
            },
            "category-disable-child",
        )
        .await
        .unwrap();
    assert!(
        master_data
            .get_product(actor, product.id.into())
            .await
            .is_ok()
    );
    assert!(
        master_data
            .create_product(
                actor,
                CreateProductRequest {
                    sku: "SKU-DISABLED-CATEGORY".into(),
                    name: "停用分类商品".into(),
                    specification: None,
                    unit: "瓶".into(),

                    category_id: Some(product_child.id),
                    attributes: Default::default(),
                    image_url: None,
                    create_shared_goods: false,
                },
                "product-disabled-category",
            )
            .await
            .is_err()
    );
    catalog
        .update_category(
            actor,
            CategoryKind::Product,
            product_child.id.into(),
            UpdateCategoryRequest {
                parent_id: Some(product_root.id),
                name: product_child.name.clone(),
                sort_order: 0,
                active: true,
            },
            "category-enable-child",
        )
        .await
        .unwrap();

    let renamed = master_data
        .update_product(
            actor,
            product.id.into(),
            UpdateProductRequest {
                name: "可口可乐".into(),
                specification: product.specification.clone(),
                unit: product.unit.clone(),
                active: true,

                category_id: product.category_id,
                attributes: Some(product.attributes.clone()),
                image_url: None,
                sync_to_goods: false,
                sync_goods_fields: None,
            },
            "product-rename-cola",
        )
        .await
        .unwrap();
    assert_eq!(renamed.name, "可口可乐");
    let renamed = master_data
        .update_product(
            actor,
            product.id.into(),
            UpdateProductRequest {
                name: "可乐".into(),
                specification: renamed.specification.clone(),
                unit: renamed.unit.clone(),
                active: true,

                category_id: renamed.category_id,
                attributes: Some(renamed.attributes.clone()),
                image_url: None,
                sync_to_goods: false,
                sync_goods_fields: None,
            },
            "product-rename-cola-back",
        )
        .await
        .unwrap();
    let renamed = master_data
        .update_product(
            actor,
            product.id.into(),
            UpdateProductRequest {
                name: "可口可乐".into(),
                specification: renamed.specification.clone(),
                unit: renamed.unit.clone(),
                active: true,

                category_id: renamed.category_id,
                attributes: Some(renamed.attributes.clone()),
                image_url: None,
                sync_to_goods: false,
                sync_goods_fields: None,
            },
            "product-rename-cola-again",
        )
        .await
        .unwrap();
    master_data
        .update_product(
            actor,
            product.id.into(),
            UpdateProductRequest {
                name: "可口可乐".into(),
                specification: renamed.specification.clone(),
                unit: renamed.unit.clone(),
                active: true,

                category_id: renamed.category_id,
                attributes: Some(renamed.attributes.clone()),
                image_url: None,
                sync_to_goods: false,
                sync_goods_fields: None,
            },
            "product-rename-cola-same",
        )
        .await
        .unwrap();
    let aliases = catalog
        .list_aliases(
            actor,
            NameOwnerKind::Product,
            product.id,
            None,
            Some(20),
            Some(0),
        )
        .await
        .unwrap();
    assert_eq!(aliases.total, 3);
    assert_eq!(
        aliases
            .items
            .iter()
            .map(|alias| alias.name.as_str())
            .collect::<Vec<_>>(),
        ["可乐", "可口可乐", "可乐"]
    );
    assert_eq!(
        aliases
            .items
            .iter()
            .map(|alias| alias.sort_order)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert!(aliases.items.iter().all(|alias| alias.source == "rename"));
    assert_eq!(aliases.items[0].changed_by, Some(user_id.as_uuid()));
    assert!(aliases.items[0].historical_changed_at.is_some());
    assert!(
        sqlx::query("UPDATE product_aliases SET name='篡改' WHERE id=?1")
            .bind(aliases.items[0].id.to_string())
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        catalog
            .update_alias(
                actor,
                NameOwnerKind::Product,
                product.id,
                aliases.items[0].id.into(),
                UpdateAliasRequest {
                    name: "篡改".into(),
                    active: false,
                    sort_order: 1,
                },
                "alias-update-rename",
            )
            .await
            .is_err()
    );
    assert!(
        catalog
            .delete_alias(
                actor,
                NameOwnerKind::Product,
                product.id,
                aliases.items[0].id.into(),
                "alias-delete-rename",
            )
            .await
            .is_err()
    );

    catalog
        .set_display_alias(
            actor,
            NameOwnerKind::Product,
            product.id,
            DisplayAliasRequest {
                sort_order: Some(1),
            },
            "alias-display-history",
        )
        .await
        .unwrap();
    let displayed = master_data
        .get_product(actor, product.id.into())
        .await
        .unwrap();
    assert_eq!(displayed.display_name, "可乐");
    assert_eq!(displayed.display_alias_sort_order, Some(1));

    let alias = catalog
        .create_alias(
            actor,
            NameOwnerKind::Product,
            product.id,
            CreateAliasRequest {
                name: "  快乐水  ".into(),
                alias_type: None,
            },
            "alias-create-cola",
        )
        .await
        .unwrap();
    assert_eq!(alias.name, "快乐水");
    assert_eq!(alias.sort_order, 4);
    assert!(
        catalog
            .create_alias(
                actor,
                NameOwnerKind::Product,
                product.id,
                CreateAliasRequest {
                    name: "快乐水".into(),
                    alias_type: None,
                },
                "alias-duplicate-cola",
            )
            .await
            .is_err()
    );
    for keyword in ["快乐水", "可乐"] {
        let found = master_data
            .list_products(actor, Some(keyword.into()), None, false, Some(20), Some(0))
            .await
            .unwrap();
        assert_eq!(found.total, 1);
        assert_eq!(found.items[0].id, product.id);
    }
    catalog
        .set_display_alias(
            actor,
            NameOwnerKind::Product,
            product.id,
            DisplayAliasRequest {
                sort_order: Some(4),
            },
            "alias-display-manual",
        )
        .await
        .unwrap();
    let reordered = catalog
        .update_alias(
            actor,
            NameOwnerKind::Product,
            product.id,
            alias.id.into(),
            UpdateAliasRequest {
                name: "快乐水".into(),
                active: true,
                sort_order: 10,
            },
            "alias-reorder-cola",
        )
        .await
        .unwrap();
    assert_eq!(reordered.sort_order, 10);
    let displayed = master_data
        .get_product(actor, product.id.into())
        .await
        .unwrap();
    assert_eq!(displayed.display_name, "快乐水");
    assert_eq!(displayed.display_alias_id, Some(alias.id));
    assert_eq!(displayed.display_alias_sort_order, Some(10));
    assert!(
        catalog
            .update_alias(
                actor,
                NameOwnerKind::Product,
                product.id,
                alias.id.into(),
                UpdateAliasRequest {
                    name: "快乐水".into(),
                    active: true,
                    sort_order: 1
                },
                "alias-reorder-history-conflict",
            )
            .await
            .is_err()
    );
    catalog
        .update_alias(
            actor,
            NameOwnerKind::Product,
            product.id,
            alias.id.into(),
            UpdateAliasRequest {
                name: "快乐水".into(),
                active: false,
                sort_order: 10,
            },
            "alias-disable-cola",
        )
        .await
        .unwrap();
    let displayed = master_data
        .get_product(actor, product.id.into())
        .await
        .unwrap();
    assert_eq!(displayed.display_name, "可口可乐");
    assert_eq!(displayed.display_alias_id, None);
    catalog
        .delete_alias(
            actor,
            NameOwnerKind::Product,
            product.id,
            alias.id.into(),
            "alias-delete-cola",
        )
        .await
        .unwrap();
    let next_alias = catalog
        .create_alias(
            actor,
            NameOwnerKind::Product,
            product.id,
            CreateAliasRequest {
                name: "新别名".into(),
                alias_type: None,
            },
            "alias-create-after-delete",
        )
        .await
        .unwrap();
    assert_eq!(next_alias.sort_order, 4);
    let ordered_names: Vec<(i64, String)> = sqlx::query_as(
        "SELECT sort_order, name FROM product_aliases WHERE owner_id=?1 ORDER BY sort_order",
    )
    .bind(product.id.to_string())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        ordered_names,
        vec![
            (1, "可乐".into()),
            (2, "可口可乐".into()),
            (3, "可乐".into()),
            (4, "新别名".into()),
        ]
    );
    catalog
        .set_display_alias(
            actor,
            NameOwnerKind::Product,
            product.id,
            DisplayAliasRequest { sort_order: None },
            "alias-display-clear",
        )
        .await
        .unwrap();

    let supplier_alias = catalog
        .create_alias(
            actor,
            NameOwnerKind::Partner,
            partner.id,
            CreateAliasRequest {
                name: "供应商打印名".into(),
                alias_type: None,
            },
            "partner-alias-display",
        )
        .await
        .unwrap();
    let partner_code_alias = catalog
        .create_alias(
            actor,
            NameOwnerKind::Partner,
            partner.id,
            CreateAliasRequest {
                name: "供应商打印名".into(),
                alias_type: Some("code".into()),
            },
            "partner-code-alias-create",
        )
        .await
        .unwrap();
    assert_eq!(partner_code_alias.alias_type, "code");
    assert_eq!(partner_code_alias.sort_order, 1);
    assert_ne!(partner_code_alias.id, supplier_alias.id);
    for keyword in [
        "P001",
        "示例商贸",
        "供应商打印名",
        "供应商可乐",
        "SUP-COLA",
        "客户可乐",
        "CUS-COLA-V2",
    ] {
        let found = master_data
            .list_products(actor, Some(keyword.into()), None, false, Some(20), Some(0))
            .await
            .unwrap();
        assert_eq!(found.total, 1, "商品搜索关键字: {keyword}");
        assert_eq!(found.items[0].id, product.id);
    }
    let found_partner = master_data
        .list_partners(
            actor,
            None,
            None,
            Some("供应商打印名".into()),
            None,
            false,
            Some(20),
            Some(0),
        )
        .await
        .unwrap();
    assert_eq!(found_partner.total, 1);
    assert_eq!(found_partner.items[0].id, partner.id);
    catalog
        .set_display_alias(
            actor,
            NameOwnerKind::Partner,
            partner.id,
            DisplayAliasRequest {
                sort_order: Some(supplier_alias.sort_order),
            },
            "partner-display-select",
        )
        .await
        .unwrap();
    let warehouse_alias = catalog
        .create_alias(
            actor,
            NameOwnerKind::Warehouse,
            warehouse.id,
            CreateAliasRequest {
                name: "仓库打印名".into(),
                alias_type: None,
            },
            "warehouse-alias-display",
        )
        .await
        .unwrap();
    catalog
        .set_display_alias(
            actor,
            NameOwnerKind::Warehouse,
            warehouse.id,
            DisplayAliasRequest {
                sort_order: Some(warehouse_alias.sort_order),
            },
            "warehouse-display-select",
        )
        .await
        .unwrap();
    catalog
        .set_display_alias(
            actor,
            NameOwnerKind::Product,
            product.id,
            DisplayAliasRequest {
                sort_order: Some(1),
            },
            "alias-display-order",
        )
        .await
        .unwrap();

    let cancel_purchase = purchase
        .create(
            actor,
            CreatePurchaseOrderRequest {
                supplier_id: partner.id,
                warehouse_id: warehouse.id,
                lines: vec![OrderLineRequest {
                    product_id: product.id,
                    quantity: Decimal::from(1),
                    unit_price: Decimal::from(10),
                    unit_id: None,
                }],
            },
            "purchase-create-cancel",
        )
        .await
        .unwrap();
    assert_eq!(
        cancel_purchase.supplier_display_name.as_deref(),
        Some("供应商打印名")
    );
    assert_eq!(
        cancel_purchase.warehouse_display_name.as_deref(),
        Some("仓库打印名")
    );
    assert_eq!(
        cancel_purchase.lines[0].product_display_name.as_deref(),
        Some("可乐")
    );
    let cancelled = purchase
        .cancel(actor, cancel_purchase.id.into(), "purchase-cancel")
        .await
        .unwrap();
    let cancelled_replay = purchase
        .cancel(actor, cancel_purchase.id.into(), "purchase-cancel")
        .await
        .unwrap();
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(cancelled.status, cancelled_replay.status);

    let cancel_sales = sales
        .create(
            actor,
            CreateSalesOrderRequest {
                customer_id: partner.id,
                warehouse_id: warehouse.id,
                lines: vec![OrderLineRequest {
                    product_id: product.id,
                    quantity: Decimal::from(1),
                    unit_price: Decimal::from(10),
                    unit_id: None,
                }],
            },
            "sales-create-cancel",
        )
        .await
        .unwrap();
    assert_eq!(
        cancel_sales.customer_display_name.as_deref(),
        Some("供应商打印名")
    );
    assert_eq!(
        cancel_sales.warehouse_display_name.as_deref(),
        Some("仓库打印名")
    );
    assert_eq!(
        cancel_sales.lines[0].product_display_name.as_deref(),
        Some("可乐")
    );
    let cancelled = sales
        .cancel(actor, cancel_sales.id.into(), "sales-cancel")
        .await
        .unwrap();
    let cancelled_replay = sales
        .cancel(actor, cancel_sales.id.into(), "sales-cancel")
        .await
        .unwrap();
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(cancelled.status, cancelled_replay.status);

    let other_actor = ActorContext {
        user_id,
        tenant_id: TenantId::new(),
        role: Role::Admin,
    };
    assert!(
        master_data
            .get_product(other_actor, product.id.into())
            .await
            .is_err()
    );
    assert_eq!(
        catalog
            .list_product_partner_links(other_actor, None, None, None, Some(20), Some(0))
            .await
            .unwrap()
            .total,
        0
    );
    assert!(
        catalog
            .update_product_partner_link(
                other_actor,
                customer_link.id.into(),
                UpdateProductPartnerLinkRequest {
                    product_id: product.id,
                    partner_id: Some(partner.id),
                    partner_role: "customer".into(),
                    product_name: Some("跨租户篡改".into()),
                    product_code: None,
                    active: true,
                },
                "link-update-cross-tenant",
            )
            .await
            .is_err()
    );

    pool.close().await;
}
