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
        cost_layer_id: None,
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

async fn set_costing_method(pool: &PgPool, tenant: TenantId, method: &str) {
    sqlx::query(
        "INSERT INTO system_settings (id,tenant_id,setting_key,value_json) \
         VALUES ('22222222-2222-7222-8222-222222222222',$1,'inventory.costing_method',$2::jsonb) \
         ON CONFLICT (tenant_id,setting_key) DO UPDATE SET value_json=excluded.value_json",
    )
    .bind(tenant.as_uuid())
    .bind(format!("\"{method}\""))
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_fifo_ledger_creates_layers_and_consumes_oldest_first() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    set_costing_method(&pool, tenant, "fifo").await;
    let ledger = PgStockLedger::new(pool.clone());

    ledger
        .post(&entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::In,
            "10",
            "2",
            "fifo-in-1",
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
            "fifo-in-2",
        ))
        .await
        .unwrap();
    assert_eq!(second.avg_cost_after, "3".parse().unwrap());

    let layer_ids: Vec<uuid::Uuid> =
        sqlx::query_scalar("SELECT id FROM cost_layers ORDER BY sequence")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(layer_ids.len(), 2);
    let methods: Vec<String> = sqlx::query_scalar("SELECT DISTINCT method FROM stock_cost_flows")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(methods, vec!["fifo".to_string()]);

    let issued = ledger
        .post(&entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::Out,
            "15",
            "0",
            "fifo-out-1",
        ))
        .await
        .unwrap();
    assert_eq!(issued.cost_amount.raw(), 400_000);
    assert_eq!(issued.quantity_after.raw(), 50_000);
    assert_eq!(issued.amount_after.raw(), 200_000);
    assert_eq!(issued.avg_cost_after, "4".parse().unwrap());

    let out_layers: Vec<uuid::Uuid> = sqlx::query_scalar(
        "SELECT cost_layer_id FROM stock_cost_flows \
         WHERE direction='out' AND method='fifo' ORDER BY unit_cost",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(out_layers, layer_ids);
}

fn pg_specific_issue(
    tenant: TenantId,
    warehouse: WarehouseId,
    sku: SkuId,
    qty: &str,
    layer_id: Option<uuid::Uuid>,
    line: &str,
) -> LedgerEntry {
    LedgerEntry {
        tenant_id: tenant,
        warehouse_id: warehouse,
        sku_id: sku,
        batch_no: String::new(),
        expire_date: None,
        direction: LedgerDirection::Out,
        movement_type: "sales_shipment".into(),
        quantity: qty.parse().unwrap(),
        unit_cost: Price6::ZERO,
        cost_override: None,
        cost_layer_id: layer_id,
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
async fn pg_specific_ledger_issues_from_the_named_layer() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    set_costing_method(&pool, tenant, "specific").await;
    let ledger = PgStockLedger::new(pool.clone());

    ledger
        .post(&entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::In,
            "10",
            "2",
            "spec-in-1",
        ))
        .await
        .unwrap();
    ledger
        .post(&entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::In,
            "10",
            "5",
            "spec-in-2",
        ))
        .await
        .unwrap();

    let layer_ids: Vec<uuid::Uuid> =
        sqlx::query_scalar("SELECT id FROM cost_layers ORDER BY sequence")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(layer_ids.len(), 2);

    let issued = ledger
        .post(&pg_specific_issue(
            tenant,
            warehouse,
            sku,
            "4",
            Some(layer_ids[1]),
            "spec-out-1",
        ))
        .await
        .unwrap();
    assert_eq!(issued.cost_amount.raw(), 200_000);
    assert_eq!(issued.quantity_after.raw(), 160_000);
    assert_eq!(issued.amount_after.raw(), 500_000);

    let out_layer: uuid::Uuid = sqlx::query_scalar(
        "SELECT cost_layer_id FROM stock_cost_flows \
         WHERE direction='out' AND method='specific'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(out_layer, layer_ids[1]);

    // Missing layer id must fail closed.
    assert!(
        ledger
            .post(&pg_specific_issue(
                tenant,
                warehouse,
                sku,
                "1",
                None,
                "spec-out-no-layer",
            ))
            .await
            .is_err()
    );
}
