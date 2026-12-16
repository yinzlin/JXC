#![cfg(feature = "postgres")]

mod support;

use chrono::Utc;
use jxc_application::{LedgerDirection, LedgerEntry, Migrator, StockLedger};
use jxc_domain::*;
use jxc_infrastructure::{PgMigrator, PgStockLedger};
use sqlx::PgPool;

async fn fixture() -> (PgPool, TenantId, WarehouseId, SkuId) {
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

    let tenant = TenantId::new();
    let unit = UnitId::new();
    let goods = Goods::new(
        tenant,
        "G-LEDGER-PG",
        "PG记账商品",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let warehouse = Warehouse::new(tenant, "W-LEDGER-PG".into(), "PG记账仓".into(), None).unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-LEDGER-PG",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();

    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG记账测试')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,name) VALUES ($1,$2,'个')")
        .bind(unit.as_uuid())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES ($1,$2,'G-LEDGER-PG','PG记账商品',$3)")
        .bind(goods.id.as_uuid()).bind(tenant.as_uuid()).bind(unit.as_uuid()).execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,'W-LEDGER-PG','PG记账仓')",
    )
    .bind(warehouse.id.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES ($1,$2,$3,'SKU-LEDGER-PG',$4,1)")
        .bind(sku.id.as_uuid()).bind(tenant.as_uuid()).bind(goods.id.as_uuid()).bind(unit.as_uuid()).execute(&pool).await.unwrap();
    (pool, tenant, warehouse.id, sku.id)
}

fn entry(
    tenant: TenantId,
    warehouse: WarehouseId,
    sku: SkuId,
    direction: LedgerDirection,
    qty: &str,
    cost: &str,
    line: &str,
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
        reference_type: "test_bill_pg".into(),
        reference_id: "bill-pg-1".into(),
        bill_id: None,
        bill_detail_id: None,
        source_line_key: line.into(),
        request_key: format!("request-{line}"),
        occurred_at: Utc::now(),
    }
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_moving_average_ledger_replay_and_append_only_constraints() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    let ledger = PgStockLedger::new(pool.clone());
    ledger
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
    assert_eq!(issued.quantity_after.raw(), 150_000);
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
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 3);
    assert!(
        ledger
            .post(&entry(
                tenant,
                warehouse,
                sku,
                LedgerDirection::Out,
                "16",
                "0",
                "out-2"
            ))
            .await
            .is_err()
    );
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
