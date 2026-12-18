#![cfg(feature = "postgres")]

mod support;

use std::sync::Arc;

use chrono::Utc;
use jxc_application::{ActorContext, Migrator, ReconciliationInspectionService};
use jxc_contracts::{ReconciliationAlertQuery, ReconciliationRunQuery};
use jxc_domain::*;
use jxc_infrastructure::{
    PgMigrator, PgReconciliationInspectionRepository, PgStockQueryRepository,
};
use sqlx::PgPool;

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_inspection_has_no_false_positive_and_locates_injected_drift() {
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
    let goods_id = uuid::Uuid::now_v7();
    let warehouse = WarehouseId::new();
    let sku = SkuId::new();
    let now = Utc::now();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG巡检')")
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
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES ($1,$2,'G-INSPECT-PG','PG巡检商品',$3)")
        .bind(goods_id)
        .bind(tenant.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,'W-INSPECT-PG','PG巡检仓')",
    )
    .bind(warehouse.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES ($1,$2,$3,'SKU-INSPECT-PG',$4,1)")
        .bind(sku.as_uuid())
        .bind(tenant.as_uuid())
        .bind(goods_id)
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO stocks \
         (id,tenant_id,warehouse_id,sku_id,batch_no,expire_date,qty,reserved_qty,avg_cost,total_amount,version,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,'INSPECT-BATCH',NULL,10,0,2.5,25,1,$5,$5)",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(tenant.as_uuid())
    .bind(warehouse.as_uuid())
    .bind(sku.as_uuid())
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_flows \
         (id,tenant_id,warehouse_id,sku_id,batch_no,direction,movement_type,qty,qty_after, \
          reference_type,reference_id,source_line_key,request_key,occurred_at,created_at) \
         VALUES ($1,$2,$3,$4,'INSPECT-BATCH','in','purchase_receipt',10,10, \
          'test_bill','inspect-bill','in-1','request-in-1',$5,$5)",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(tenant.as_uuid())
    .bind(warehouse.as_uuid())
    .bind(sku.as_uuid())
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_cost_flows \
         (id,tenant_id,warehouse_id,sku_id,batch_no,direction,qty,unit_cost,amount,method, \
          is_estimated,reversed,occurred_at,created_at) \
         VALUES ($1,$2,$3,$4,'INSPECT-BATCH','in',10,2.5,25,'moving_avg',FALSE,FALSE,$5,$5)",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(tenant.as_uuid())
    .bind(warehouse.as_uuid())
    .bind(sku.as_uuid())
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();

    let service = ReconciliationInspectionService::new(
        Arc::new(PgReconciliationInspectionRepository::new(pool.clone())),
        Arc::new(PgStockQueryRepository::new(pool.clone())),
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
    assert_eq!(clean.flows_scanned, 1);
    assert_eq!(clean.cost_flows_scanned, 1);
    assert_eq!(clean.issues_total, 0);

    let clean_alerts = service
        .list_alerts(admin, ReconciliationAlertQuery::default())
        .await
        .unwrap();
    assert_eq!(clean_alerts.total, 0, "正常账簿不应误报告警");

    sqlx::query("UPDATE stocks SET qty=11 WHERE tenant_id=$1")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO stocks \
         (id,tenant_id,warehouse_id,sku_id,batch_no,expire_date,qty,reserved_qty,avg_cost,total_amount,version,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,'MISSING-COST-BATCH',NULL,1,0,2.5,2.5,1,$5,$5)",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(tenant.as_uuid())
    .bind(warehouse.as_uuid())
    .bind(sku.as_uuid())
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_flows \
         (id,tenant_id,warehouse_id,sku_id,batch_no,direction,movement_type,qty,qty_after, \
          reference_type,reference_id,source_line_key,request_key,occurred_at,created_at) \
         VALUES ($1,$2,$3,$4,'MISSING-COST-BATCH','in','purchase_receipt',1,1, \
          'test_bill','inspect-bill','missing-cost-1','request-missing-cost-1',$5,$5)",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(tenant.as_uuid())
    .bind(warehouse.as_uuid())
    .bind(sku.as_uuid())
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();

    let runs = service.inspect_all(now).await.unwrap();
    assert_eq!(runs.len(), 1);
    let drifted = &runs[0];
    assert!(!drifted.balanced);
    assert_eq!(drifted.tenant_id, tenant.as_uuid());
    assert_eq!(drifted.issues_total, 2);
    assert_eq!(drifted.quantity_issues, 1);
    assert_eq!(drifted.cost_issues, 1);
    assert_eq!(drifted.cost_flows_scanned, 1);

    let listed = service
        .list_runs(admin, ReconciliationRunQuery::default())
        .await
        .unwrap();
    assert_eq!(listed.total, 2);
    assert!(listed.items.iter().any(|run| run.id == clean.id));
    assert!(listed.items.iter().any(|run| run.id == drifted.id));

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
        assert_eq!(alert.sku_code, "SKU-INSPECT-PG");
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
    pool.close().await;
}
