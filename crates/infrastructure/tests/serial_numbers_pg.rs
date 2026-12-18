#![cfg(feature = "postgres")]

mod support;

use jxc_application::Migrator;
use jxc_domain::*;
use jxc_infrastructure::{PgMigrator, PgSerialNumberRepository};
use sqlx::PgPool;
use uuid::Uuid;

async fn fixture() -> (
    PgPool,
    TenantId,
    TenantId,
    SkuId,
    SkuId,
    WarehouseId,
    WarehouseId,
) {
    let url = support::postgres_test_database_url("JXC_INFRA_TEST_DATABASE_URL");
    let pool = PgPool::connect(&url).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    PgMigrator(pool.clone()).migrate().await.unwrap();

    let first = TenantId::new();
    let second = TenantId::new();
    let units = [UnitId::new(), UnitId::new()];

    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'序列号租户A-PG'),($2,'序列号租户B-PG')")
        .bind(first.as_uuid())
        .bind(second.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,name) VALUES ($1,$2,'个'),($3,$4,'个')")
        .bind(units[0].as_uuid())
        .bind(first.as_uuid())
        .bind(units[1].as_uuid())
        .bind(second.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    let mut skus = Vec::new();
    let mut warehouses = Vec::new();
    for (index, tenant) in [first, second].into_iter().enumerate() {
        let unit = units[index];
        let goods = Goods::new(
            tenant,
            format!("G-SN-{index}-PG"),
            format!("序列号商品{index}PG"),
            None,
            "个",
            None,
            GoodsFlags::default(),
        )
        .unwrap();
        let sku = Sku::new(
            tenant,
            goods.id,
            format!("SKU-SN-{index}-PG"),
            "个",
            Rate6::from_raw(1_000_000),
            None,
            None,
        )
        .unwrap();
        let warehouse = Warehouse::new(
            tenant,
            format!("W-SN-{index}-PG"),
            format!("序列号仓{index}PG"),
            None,
        )
        .unwrap();
        sqlx::query(
            "INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(goods.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(&goods.goods_code)
        .bind(&goods.name)
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES ($1,$2,$3,$4,$5,1000000)")
            .bind(sku.id.as_uuid())
            .bind(tenant.as_uuid())
            .bind(goods.id.as_uuid())
            .bind(&sku.sku_code)
            .bind(unit.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,$3,$4)")
            .bind(warehouse.id.as_uuid())
            .bind(tenant.as_uuid())
            .bind(&warehouse.code)
            .bind(&warehouse.name)
            .execute(&pool)
            .await
            .unwrap();
        skus.push(sku.id);
        warehouses.push(warehouse.id);
    }
    (
        pool,
        first,
        second,
        skus[0],
        skus[1],
        warehouses[0],
        warehouses[1],
    )
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_serial_numbers_are_tenant_unique_and_keep_lifecycle_state() {
    let (pool, first, second, sku_a, sku_b, warehouse_a, warehouse_b) = fixture().await;
    let repo = PgSerialNumberRepository::new(pool);
    let layer = CostLayerId::from(Uuid::now_v7());

    let first_serial = SerialNumber::new(
        first,
        sku_a,
        warehouse_a,
        "SN-SHARED".into(),
        Some(layer),
        None,
    )
    .unwrap();
    let second_serial =
        SerialNumber::new(second, sku_b, warehouse_b, "SN-SHARED".into(), None, None).unwrap();
    repo.create_many(&[first_serial.clone(), second_serial.clone()])
        .await
        .unwrap();

    let duplicate =
        SerialNumber::new(first, sku_a, warehouse_a, "SN-SHARED".into(), None, None).unwrap();
    assert!(repo.create_many(&[duplicate]).await.is_err());
    assert!(repo.find_by_no(first, "SN-SHARED").await.unwrap().is_some());
    assert!(
        repo.find_by_no(second, "SN-SHARED")
            .await
            .unwrap()
            .is_some()
    );

    let mut issued = first_serial;
    issued
        .issue(Some(layer), "sales_bill".into(), "SO-1".into())
        .unwrap();
    repo.update(&issued).await.unwrap();
    let shipped = repo
        .list(first, None, None, Some(SerialNumberStatus::Shipped), 10, 0)
        .await
        .unwrap();
    assert_eq!(shipped.total, 1);
    assert_eq!(shipped.items[0].reference_id.as_deref(), Some("SO-1"));

    issued
        .return_to_stock("return_bill".into(), "RT-1".into())
        .unwrap();
    repo.update(&issued).await.unwrap();
    let in_stock = repo
        .list(first, None, None, Some(SerialNumberStatus::InStock), 10, 0)
        .await
        .unwrap();
    assert_eq!(in_stock.total, 1);
    assert_eq!(in_stock.items[0].cost_layer_id, Some(layer));
}
