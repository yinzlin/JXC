use jxc_domain::{Page, Pagination, PartnerKind, Product, ProductId, TenantId};
use jxc_infrastructure::PgRepositories;
use serde_json::json;
use sqlx::PgPool;

fn database_url() -> String {
    let url = std::env::var("JXC_INFRA_TEST_DATABASE_URL")
        .expect("JXC_INFRA_TEST_DATABASE_URL 必须指向专用测试库（数据库名应以 _test 结尾）");
    assert!(url.contains("_test"), "拒绝在非测试数据库执行重置");
    url
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn migrations_tenant_isolation_constraints_and_append_only_ledger() {
    let url = database_url();
    let pool = PgPool::connect(&url).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    let migrator = sqlx::migrate!("../../migrations");
    migrator.run(&pool).await.unwrap();
    migrator.run(&pool).await.unwrap();

    let tenant_a = TenantId::new();
    let tenant_b = TenantId::new();
    sqlx::query("INSERT INTO tenants (id, name) VALUES ($1, 'A'), ($2, 'B')")
        .bind(tenant_a.as_uuid())
        .bind(tenant_b.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    let repositories = PgRepositories::new(pool.clone());
    let products = repositories.product_repository();
    let product = Product::new(
        tenant_a,
        "SKU-ISO".into(),
        "租户隔离商品".into(),
        None,
        "件".into(),
        json!({}),
    )
    .unwrap();
    products.create(&product).await.unwrap();

    assert!(products.find(tenant_a, product.id).await.unwrap().is_some());
    assert!(products.find(tenant_b, product.id).await.unwrap().is_none());
    let page: Page<Product> = products
        .list(
            tenant_b,
            None,
            Pagination {
                limit: 20,
                offset: 0,
            },
        )
        .await
        .unwrap();
    assert!(page.items.is_empty());

    let duplicate = Product::new(
        tenant_a,
        "SKU-ISO".into(),
        "重复 SKU".into(),
        None,
        "件".into(),
        json!({}),
    )
    .unwrap();
    assert!(products.create(&duplicate).await.is_err());

    let invalid_metadata = sqlx::query("UPDATE products SET metadata='[]'::jsonb WHERE id=$1")
        .bind(product.id.as_uuid())
        .execute(&pool)
        .await;
    assert!(invalid_metadata.is_err(), "扩展元数据必须是 JSON 对象");
    let oversized_metadata = sqlx::query(
        "UPDATE products SET metadata=jsonb_build_object('value', repeat('x', 16385)) WHERE id=$1",
    )
    .bind(product.id.as_uuid())
    .execute(&pool)
    .await;
    assert!(oversized_metadata.is_err(), "扩展元数据不得超过 16 KiB");

    let other_tenant_duplicate = Product::new(
        tenant_b,
        "SKU-ISO".into(),
        "另一租户同名 SKU".into(),
        None,
        "件".into(),
        json!({}),
    )
    .unwrap();
    products.create(&other_tenant_duplicate).await.unwrap();

    let warehouse =
        jxc_domain::Warehouse::new(tenant_a, "WH-ISO".into(), "隔离仓库".into(), None).unwrap();
    repositories
        .warehouse_repository()
        .create(&warehouse)
        .await
        .unwrap();
    let partner = jxc_domain::Partner::new(
        tenant_a,
        PartnerKind::Supplier,
        "SUP-ISO".into(),
        "隔离供应商".into(),
        None,
        None,
    )
    .unwrap();
    repositories
        .partner_repository()
        .create(&partner)
        .await
        .unwrap();

    sqlx::query(
        r#"INSERT INTO stock_movements
           (id, tenant_id, warehouse_id, product_id, movement_type, quantity,
            balance_after, reference_type, reference_id)
           VALUES ($1,$2,$3,$4,'adjustment_in',1,1,'test',$5)"#,
    )
    .bind(jxc_domain::StockMovementId::new().as_uuid())
    .bind(tenant_a.as_uuid())
    .bind(warehouse.id.as_uuid())
    .bind(product.id.as_uuid())
    .bind(product.id.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let update = sqlx::query("UPDATE stock_movements SET note='mutated'")
        .execute(&pool)
        .await;
    assert!(update.is_err(), "库存台账必须禁止更新");
    let delete = sqlx::query("DELETE FROM stock_movements")
        .execute(&pool)
        .await;
    assert!(delete.is_err(), "库存台账必须禁止删除");

    let same_sku_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM products WHERE tenant_id=$1 AND sku='SKU-ISO'")
            .bind(tenant_a.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(same_sku_count, 1);
    assert_ne!(product.id, ProductId::new());
    pool.close().await;
}
