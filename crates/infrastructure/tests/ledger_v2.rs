#![cfg(feature = "sqlite")]

use chrono::Utc;
use jxc_application::{LedgerDirection, LedgerEntry, Migrator, StockLedger};
use jxc_domain::*;
use jxc_infrastructure::{SqliteMigrator, SqliteStockLedger};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn fixture() -> (sqlx::SqlitePool, TenantId, WarehouseId, SkuId) {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    SqliteMigrator(pool.clone()).migrate().await.unwrap();
    let tenant = TenantId::new();
    let unit = UnitId::new();
    let goods = Goods::new(
        tenant,
        "G-LEDGER",
        "记账商品",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let warehouse = Warehouse::new(tenant, "W-LEDGER".into(), "记账仓".into(), None).unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-LEDGER",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();

    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'记账测试')")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,name) VALUES (?1,?2,'个')")
        .bind(unit.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) \
         VALUES (?1,?2,'G-LEDGER','记账商品',?3)",
    )
    .bind(goods.id.to_string())
    .bind(tenant.to_string())
    .bind(unit.to_string())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-LEDGER','记账仓')",
    )
    .bind(warehouse.id.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) \
         VALUES (?1,?2,?3,'SKU-LEDGER',?4,1000000)",
    )
    .bind(sku.id.to_string())
    .bind(tenant.to_string())
    .bind(goods.id.to_string())
    .bind(unit.to_string())
    .execute(&pool)
    .await
    .unwrap();
    (pool, tenant, warehouse.id, sku.id)
}

fn entry(
    tenant: TenantId,
    warehouse: WarehouseId,
    sku: SkuId,
    direction: LedgerDirection,
    qty: &str,
    cost: &str,
    source_line: &str,
) -> LedgerEntry {
    LedgerEntry {
        tenant_id: tenant,
        warehouse_id: warehouse,
        sku_id: sku,
        batch_no: String::new(),
        expire_date: None,
        direction,
        movement_type: match direction {
            LedgerDirection::In => "purchase_receipt".into(),
            LedgerDirection::Out => "sales_shipment".into(),
            LedgerDirection::Adjust => "cost_adjust".into(),
        },
        quantity: qty.parse().unwrap(),
        unit_cost: cost.parse().unwrap(),
        cost_override: None,
        allow_negative_stock: false,
        expired_release: false,
        released_reserved_quantity: Qty4::ZERO,
        reference_type: "test_bill".into(),
        reference_id: "bill-1".into(),
        bill_id: None,
        bill_detail_id: None,
        source_line_key: source_line.into(),
        request_key: format!("request-{source_line}"),
        occurred_at: Utc::now(),
    }
}

#[tokio::test]
async fn moving_average_ledger_replay_and_insufficient_stock() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    let ledger = SqliteStockLedger::new(pool.clone());

    let first = ledger
        .post(&entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::In,
            "10",
            "2",
            "in-1",
        ))
        .await
        .unwrap();
    assert_eq!(first.quantity_after, "10".parse().unwrap());
    assert_eq!(first.amount_after.raw(), 200_000);

    let second = ledger
        .post(&entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::In,
            "10",
            "4",
            "in-2",
        ))
        .await
        .unwrap();
    assert_eq!(second.avg_cost_after, "3".parse().unwrap());
    assert_eq!(second.amount_after.raw(), 600_000);

    let issued = ledger
        .post(&entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::Out,
            "5",
            "0",
            "out-1",
        ))
        .await
        .unwrap();
    assert_eq!(issued.quantity_after, "15".parse().unwrap());
    assert_eq!(issued.cost_amount.raw(), 150_000);
    assert_eq!(issued.amount_after.raw(), 450_000);

    let replay = ledger
        .post(&entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::Out,
            "5",
            "0",
            "out-1",
        ))
        .await
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.quantity_after, "15".parse().unwrap());

    let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(before, 3);

    let error = ledger
        .post(&entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::Out,
            "16",
            "0",
            "out-2",
        ))
        .await;
    assert!(error.is_err());
    let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(after, 3, "失败事务不得写流水");
    let qty: i64 = sqlx::query_scalar("SELECT qty FROM stocks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(qty, 150_000);

    assert!(
        sqlx::query("UPDATE stock_flows SET qty=1")
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM stock_cost_flows")
            .execute(&pool)
            .await
            .is_err()
    );
}
