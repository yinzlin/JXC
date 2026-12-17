#![cfg(feature = "sqlite")]

use std::collections::BTreeSet;

use chrono::Utc;
use jxc_application::{
    LedgerDirection, LedgerEntry, Migrator, StockLedger, StockLedgerQueryRepository,
};
use jxc_domain::*;
use jxc_infrastructure::{SqliteMigrator, SqliteStockLedger, SqliteStockQueryRepository};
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
        "G-RECON",
        "对账商品",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let warehouse = Warehouse::new(tenant, "W-RECON".into(), "对账仓".into(), None).unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-RECON",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'对账测试')")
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
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES (?1,?2,'G-RECON','对账商品',?3)")
        .bind(goods.id.to_string())
        .bind(tenant.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-RECON','对账仓')",
    )
    .bind(warehouse.id.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES (?1,?2,?3,'SKU-RECON',?4,1000000)")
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
    key: &str,
) -> LedgerEntry {
    LedgerEntry {
        tenant_id: tenant,
        warehouse_id: warehouse,
        sku_id: sku,
        batch_no: "RECON-BATCH".into(),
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
        reference_id: "recon-bill".into(),
        bill_id: None,
        bill_detail_id: None,
        source_line_key: key.into(),
        request_key: format!("request-{key}"),
        occurred_at: Utc::now(),
    }
}

#[tokio::test]
async fn sqlite_reconciliation_is_clean_then_locates_injected_balance_and_cost_drift() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    let ledger = SqliteStockLedger::new(pool.clone());
    ledger
        .post(&entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::In,
            "10",
            "2.5",
            "in-1",
        ))
        .await
        .unwrap();
    ledger
        .post(&entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::Out,
            "4",
            "2.5",
            "out-1",
        ))
        .await
        .unwrap();

    let query = SqliteStockQueryRepository::new(pool.clone());
    let scope = BTreeSet::from([warehouse]);
    let clean = query
        .reconcile_stocks(tenant, &scope, None, Utc::now())
        .await
        .unwrap();
    assert!(clean.balanced, "{:?}", clean.issues);
    assert_eq!(clean.stocks_scanned, 1);
    assert_eq!(clean.flows_scanned, 2);
    assert_eq!(clean.cost_flows_scanned, 2);

    // Simulate drift in the mutable balance projection only. Append-only flow
    // triggers remain untouched and are separately covered by ledger tests.
    sqlx::query(
        "UPDATE stocks SET qty=qty+10000,total_amount=total_amount+20000 WHERE tenant_id=?1",
    )
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let drifted = query
        .reconcile_stocks(tenant, &scope, Some(warehouse), Utc::now())
        .await
        .unwrap();
    assert!(!drifted.balanced);
    assert_eq!(drifted.quantity_issues, 1);
    assert_eq!(drifted.cost_issues, 1);
    assert_eq!(drifted.flow_balance_issues, 0);
    assert_eq!(drifted.issues_total, 2);
    assert_eq!(drifted.issues[0].kind, "quantity_mismatch");
    assert_eq!(drifted.issues[0].difference, "1.0000");
    assert_eq!(drifted.issues[1].kind, "cost_mismatch");
    assert_eq!(drifted.issues[1].difference, "2.0000");
    assert_eq!(drifted.issues[0].sku_code, "SKU-RECON");
    assert_eq!(drifted.issues[0].batch_no, "RECON-BATCH");
    assert_eq!(drifted.issues[0].warehouse_id, warehouse.as_uuid());
    assert_eq!(drifted.issues[0].sku_id, sku.as_uuid());
    assert!(drifted.issues[0].stock_id.is_some());
}
