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
        cost_layer_id: None,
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

async fn set_costing_method(pool: &sqlx::SqlitePool, tenant: TenantId, method: &str) {
    sqlx::query(
        "INSERT INTO system_settings (id,tenant_id,setting_key,value_json) \
         VALUES ('22222222-2222-7222-8222-222222222222',?1,'inventory.costing_method',?2) \
         ON CONFLICT (tenant_id,setting_key) DO UPDATE SET value_json=excluded.value_json",
    )
    .bind(tenant.to_string())
    .bind(format!("\"{method}\""))
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn fifo_ledger_creates_layers_and_consumes_oldest_first() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    set_costing_method(&pool, tenant, "fifo").await;
    let ledger = SqliteStockLedger::new(pool.clone());

    let first = ledger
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
    assert_eq!(first.amount_after.raw(), 200_000);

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

    let layer_ids: Vec<String> = sqlx::query_scalar("SELECT id FROM cost_layers ORDER BY sequence")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(layer_ids.len(), 2);
    let methods: Vec<String> = sqlx::query_scalar("SELECT DISTINCT method FROM stock_cost_flows")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(methods, vec!["fifo".to_string()]);
    let unlinked: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM stock_cost_flows WHERE cost_layer_id IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(unlinked, 0);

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
    assert_eq!(issued.quantity_after, "5".parse().unwrap());
    assert_eq!(issued.amount_after.raw(), 200_000);
    assert_eq!(issued.avg_cost_after, "4".parse().unwrap());

    let out_layers: Vec<String> = sqlx::query_scalar(
        "SELECT cost_layer_id FROM stock_cost_flows \
         WHERE direction='out' AND method='fifo' ORDER BY unit_cost",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(out_layers, layer_ids);

    let out_amounts: Vec<i64> = sqlx::query_scalar(
        "SELECT amount FROM stock_cost_flows WHERE direction='out' ORDER BY unit_cost",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(out_amounts, vec![200_000, 200_000]);

    let final_issue = ledger
        .post(&entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::Out,
            "5",
            "0",
            "fifo-out-2",
        ))
        .await
        .unwrap();
    assert_eq!(final_issue.cost_amount.raw(), 200_000);
    assert_eq!(final_issue.quantity_after, Qty4::ZERO);
    assert_eq!(final_issue.amount_after, Money4::ZERO);
    assert_eq!(final_issue.avg_cost_after, Price6::ZERO);
}

#[tokio::test]
async fn layered_issue_without_receipt_is_rejected() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    set_costing_method(&pool, tenant, "fifo").await;
    let ledger = SqliteStockLedger::new(pool.clone());

    // Seed a stock row directly: switching an existing moving-average balance
    // to FIFO has no layers to consume and must fail closed.
    sqlx::query(
        "INSERT INTO stocks (id,tenant_id,warehouse_id,sku_id,batch_no,qty,avg_cost, \
         total_amount,version,created_at,updated_at) \
         VALUES ('33333333-3333-7333-8333-333333333333',?1,?2,?3,'',100000,2000000,200000,0, \
         '2026-01-01T00:00:00.000Z','2026-01-01T00:00:00.000Z')",
    )
    .bind(tenant.to_string())
    .bind(warehouse.to_string())
    .bind(sku.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let error = ledger
        .post(&entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::Out,
            "1",
            "0",
            "fifo-no-layer",
        ))
        .await;
    assert!(error.is_err());
    let flows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_cost_flows")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(flows, 0);
}

fn specific_issue_entry(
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
        reference_type: "test_bill".into(),
        reference_id: "bill-1".into(),
        bill_id: None,
        bill_detail_id: None,
        source_line_key: line.into(),
        request_key: format!("request-{line}"),
        occurred_at: Utc::now(),
    }
}

#[tokio::test]
async fn specific_ledger_issues_from_the_named_layer() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    set_costing_method(&pool, tenant, "specific").await;
    let ledger = SqliteStockLedger::new(pool.clone());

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
        sqlx::query_scalar::<_, String>("SELECT id FROM cost_layers ORDER BY sequence")
            .fetch_all(&pool)
            .await
            .unwrap()
            .into_iter()
            .map(|id| id.parse().unwrap())
            .collect();
    assert_eq!(layer_ids.len(), 2);

    // Issue from the expensive layer only, leaving the cheap layer untouched.
    let issued = ledger
        .post(&specific_issue_entry(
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
    assert_eq!(issued.quantity_after, "16".parse().unwrap());
    assert_eq!(issued.amount_after.raw(), 500_000);
    let out_layer: String = sqlx::query_scalar(
        "SELECT cost_layer_id FROM stock_cost_flows WHERE direction='out' AND method='specific'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(out_layer, layer_ids[1].to_string());
}

#[tokio::test]
async fn specific_ledger_rejects_missing_layer() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    set_costing_method(&pool, tenant, "specific").await;
    let ledger = SqliteStockLedger::new(pool.clone());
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

    // No layer id supplied must fail closed rather than guess a cost.
    assert!(
        ledger
            .post(&specific_issue_entry(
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
    // A layer id from another stock also fails (missing in this stock).
    assert!(
        ledger
            .post(&specific_issue_entry(
                tenant,
                warehouse,
                sku,
                "1",
                Some(uuid::Uuid::now_v7()),
                "spec-out-unknown-layer",
            ))
            .await
            .is_err()
    );
    let flows: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM stock_cost_flows WHERE direction='out'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(flows, 0);
}
