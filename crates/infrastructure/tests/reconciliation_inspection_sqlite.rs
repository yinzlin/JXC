#![cfg(feature = "sqlite")]

use std::sync::Arc;

use chrono::Utc;
use jxc_application::{
    ActorContext, LedgerDirection, LedgerEntry, Migrator, ReconciliationInspectionService,
    StockLedger,
};
use jxc_contracts::{ReconciliationAlertQuery, ReconciliationRunQuery};
use jxc_domain::*;
use jxc_infrastructure::{
    SqliteMigrator, SqliteReconciliationInspectionRepository, SqliteStockLedger,
    SqliteStockQueryRepository,
};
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
        "G-INSPECT",
        "巡检商品",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let warehouse = Warehouse::new(tenant, "W-INSPECT".into(), "巡检仓".into(), None).unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-INSPECT",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();

    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'巡检测试')")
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
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES (?1,?2,'G-INSPECT','巡检商品',?3)")
        .bind(goods.id.to_string())
        .bind(tenant.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-INSPECT','巡检仓')",
    )
    .bind(warehouse.id.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES (?1,?2,?3,'SKU-INSPECT',?4,1000000)")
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
        batch_no: "INSPECT-BATCH".into(),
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
        reference_id: "inspect-bill".into(),
        bill_id: None,
        bill_detail_id: None,
        source_line_key: key.into(),
        request_key: format!("request-{key}"),
        occurred_at: Utc::now(),
    }
}

#[tokio::test]
async fn sqlite_inspection_has_no_false_positive_and_locates_injected_drift() {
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

    let service = ReconciliationInspectionService::new(
        Arc::new(SqliteReconciliationInspectionRepository::new(pool.clone())),
        Arc::new(SqliteStockQueryRepository::new(pool.clone())),
    );
    let admin = ActorContext {
        user_id: UserId::new(),
        tenant_id: tenant,
        role: Role::Admin,
    };

    let clean = service.run_current_tenant(admin).await.unwrap();
    assert!(clean.balanced);
    assert_eq!(clean.tenant_id, tenant.as_uuid());
    assert_eq!(clean.stocks_scanned, 1);
    assert_eq!(clean.flows_scanned, 2);
    assert_eq!(clean.cost_flows_scanned, 2);
    assert_eq!(clean.issues_total, 0);

    let runs = service
        .list_runs(admin, ReconciliationRunQuery::default())
        .await
        .unwrap();
    assert_eq!(runs.total, 1);
    assert_eq!(runs.items[0].id, clean.id);
    assert_eq!(runs.items[0].tenant_id, tenant.as_uuid());
    assert!(runs.items[0].balanced);
    assert_eq!(runs.items[0].issues_total, 0);
    let clean_alerts = service
        .list_alerts(admin, ReconciliationAlertQuery::default())
        .await
        .unwrap();
    assert_eq!(clean_alerts.total, 0, "正常账簿不应误报告警");

    // Simulate balance drift and a stock row whose quantity flow has no
    // matching cost flow. Quantity flows stay append-only and still point back
    // to the source bill; the new batch is inserted directly to omit that cost
    // projection without violating the append-only cost ledger constraint.
    sqlx::query("UPDATE stocks SET qty=qty+10000 WHERE tenant_id=?1 AND batch_no='INSPECT-BATCH'")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let missing_stock = StockId::new().to_string();
    let missing_flow = StockFlowId::new().to_string();
    sqlx::query(
        "INSERT INTO stocks \
         (id,tenant_id,warehouse_id,sku_id,batch_no,qty,reserved_qty,avg_cost,total_amount,version,created_at,updated_at) \
         VALUES (?1,?2,?3,?4,'MISSING-COST-BATCH',10000,0,250000,25000,1,?5,?5)",
    )
    .bind(&missing_stock)
    .bind(tenant.to_string())
    .bind(warehouse.to_string())
    .bind(sku.to_string())
    .bind("2026-12-18T00:00:00.000Z")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_flows \
         (id,tenant_id,warehouse_id,sku_id,batch_no,direction,movement_type,qty,qty_after, \
          reference_type,reference_id,source_line_key,request_key,occurred_at,created_at) \
         VALUES (?1,?2,?3,?4,'MISSING-COST-BATCH','in','purchase_receipt',10000,10000, \
          'test_bill','inspect-bill','missing-cost-1','request-missing-cost-1',?5,?5)",
    )
    .bind(&missing_flow)
    .bind(tenant.to_string())
    .bind(warehouse.to_string())
    .bind(sku.to_string())
    .bind("2026-12-18T00:00:00.000Z")
    .execute(&pool)
    .await
    .unwrap();

    let runs = service.inspect_all(Utc::now()).await.unwrap();
    assert_eq!(runs.len(), 1);
    let drifted = &runs[0];
    assert!(!drifted.balanced);
    assert_eq!(drifted.tenant_id, tenant.as_uuid());
    assert_eq!(drifted.issues_total, 2);
    assert_eq!(drifted.quantity_issues, 1);
    assert_eq!(drifted.cost_issues, 1);
    assert_eq!(drifted.cost_flows_scanned, 2);

    let open = service
        .list_alerts(
            admin,
            ReconciliationAlertQuery {
                resolved: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(open.total, 2);
    let quantity = open
        .items
        .iter()
        .find(|alert| alert.kind == "quantity_mismatch")
        .expect("数量差异应落库");
    let cost = open
        .items
        .iter()
        .find(|alert| alert.kind == "cost_mismatch")
        .expect("缺失成本流水应落库为金额差异告警");

    for alert in [quantity, cost] {
        assert_eq!(alert.tenant_id, tenant.as_uuid());
        assert_eq!(alert.run_id, drifted.id);
        assert_eq!(alert.warehouse_id, warehouse.as_uuid());
        assert_eq!(alert.sku_id, sku.as_uuid());
        assert_eq!(alert.sku_code, "SKU-INSPECT");
        assert_eq!(alert.reference_type.as_deref(), Some("test_bill"));
        assert_eq!(alert.reference_id.as_deref(), Some("inspect-bill"));
        assert!(alert.stock_id.is_some());
        assert!(alert.flow_id.is_some());
        assert!(!alert.resolved);
    }
    assert_eq!(quantity.batch_no, "INSPECT-BATCH");
    assert_eq!(quantity.difference, "1.0000");
    assert_eq!(cost.batch_no, "MISSING-COST-BATCH");
    assert_eq!(cost.expected, "0.0000");
    assert_eq!(cost.actual, "2.5000");

    for alert in open.items {
        let resolved = service
            .resolve_alert(
                admin,
                ReconciliationAlertId::from(alert.id),
                "已核对并补录成本流水",
            )
            .await
            .unwrap();
        assert!(resolved.resolved);
        assert!(resolved.resolved_at.is_some());
    }
    let still_open = service
        .list_alerts(
            admin,
            ReconciliationAlertQuery {
                resolved: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(still_open.total, 0);
    let resolved = service
        .list_alerts(
            admin,
            ReconciliationAlertQuery {
                resolved: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(resolved.total, 2);
}
