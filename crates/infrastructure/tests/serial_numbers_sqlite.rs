#![cfg(feature = "sqlite")]

use jxc_application::Migrator;
use jxc_domain::*;
use jxc_infrastructure::{SqliteMigrator, SqliteSerialNumberRepository};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use uuid::Uuid;

async fn fixture() -> (
    SqlitePool,
    TenantId,
    TenantId,
    SkuId,
    SkuId,
    WarehouseId,
    WarehouseId,
) {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    SqliteMigrator(pool.clone()).migrate().await.unwrap();

    let first = TenantId::new();
    let second = TenantId::new();
    let units = [UnitId::new(), UnitId::new()];

    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'序列号租户A'),(?2,'序列号租户B')")
        .bind(first.to_string())
        .bind(second.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,name) VALUES (?1,?2,'个'),(?3,?4,'个')")
        .bind(units[0].to_string())
        .bind(first.to_string())
        .bind(units[1].to_string())
        .bind(second.to_string())
        .execute(&pool)
        .await
        .unwrap();

    let mut skus = Vec::new();
    let mut warehouses = Vec::new();
    for (index, tenant) in [first, second].into_iter().enumerate() {
        let unit = units[index];
        let goods = Goods::new(
            tenant,
            format!("G-SN-{index}"),
            format!("序列号商品{index}"),
            None,
            "个",
            None,
            GoodsFlags::default(),
        )
        .unwrap();
        let sku = Sku::new(
            tenant,
            goods.id,
            format!("SKU-SN-{index}"),
            "个",
            Rate6::from_raw(1_000_000),
            None,
            None,
        )
        .unwrap();
        let warehouse = Warehouse::new(
            tenant,
            format!("W-SN-{index}"),
            format!("序列号仓{index}"),
            None,
        )
        .unwrap();
        sqlx::query(
            "INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES (?1,?2,?3,?4,?5)",
        )
        .bind(goods.id.to_string())
        .bind(tenant.to_string())
        .bind(&goods.goods_code)
        .bind(&goods.name)
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES (?1,?2,?3,?4,?5,1000000)")
            .bind(sku.id.to_string())
            .bind(tenant.to_string())
            .bind(goods.id.to_string())
            .bind(&sku.sku_code)
            .bind(unit.to_string())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,?3,?4)")
            .bind(warehouse.id.to_string())
            .bind(tenant.to_string())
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
async fn sqlite_serial_numbers_are_tenant_unique_and_keep_lifecycle_state() {
    let (pool, first, second, sku_a, sku_b, warehouse_a, warehouse_b) = fixture().await;
    let repo = SqliteSerialNumberRepository::new(pool);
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
