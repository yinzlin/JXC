#![cfg(feature = "postgres")]

mod support;

use std::collections::BTreeSet;

use chrono::Utc;
use jxc_application::{Migrator, StockLedgerQueryRepository};
use jxc_domain::*;
use jxc_infrastructure::{PgMigrator, PgStockQueryRepository};
use sqlx::PgPool;

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_reconciliation_reports_clean_and_injected_drift() {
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
    let stock_id = uuid::Uuid::now_v7();
    let now = Utc::now();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG对账')")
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
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES ($1,$2,'G-RECON-PG','PG对账商品',$3)")
        .bind(goods_id)
        .bind(tenant.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,'W-RECON-PG','PG对账仓')",
    )
    .bind(warehouse.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES ($1,$2,$3,'SKU-RECON-PG',$4,1)")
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
         VALUES ($1,$2,$3,$4,'B-RECON',NULL,10,0,2.5,25,1,$5,$5)",
    )
    .bind(stock_id)
    .bind(tenant.as_uuid())
    .bind(warehouse.as_uuid())
    .bind(sku.as_uuid())
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    for (direction, qty, qty_after, amount, key) in [(
        "in",
        rust_decimal::Decimal::new(100_000, 4),
        rust_decimal::Decimal::new(100_000, 4),
        rust_decimal::Decimal::new(250_000, 4),
        "in",
    )] {
        let flow_id = uuid::Uuid::now_v7();
        sqlx::query(
            "INSERT INTO stock_flows \
             (id,tenant_id,warehouse_id,sku_id,batch_no,direction,movement_type,qty,qty_after,reference_type,reference_id,source_line_key,request_key,occurred_at,created_at) \
             VALUES ($1,$2,$3,$4,'B-RECON',$5,'purchase_receipt',$6,$7,'test','recon-bill',$8,$9,$10,$10)",
        )
        .bind(flow_id)
        .bind(tenant.as_uuid())
        .bind(warehouse.as_uuid())
        .bind(sku.as_uuid())
        .bind(direction)
        .bind(qty)
        .bind(qty_after)
        .bind(key)
        .bind(format!("request-{key}"))
        .bind(now)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO stock_cost_flows \
             (id,tenant_id,warehouse_id,sku_id,batch_no,direction,qty,unit_cost,amount,method,is_estimated,reversed,occurred_at,created_at) \
             VALUES ($1,$2,$3,$4,'B-RECON',$5,$6,2.5,$7,'moving_avg',FALSE,FALSE,$8,$8)",
        )
        .bind(uuid::Uuid::now_v7())
        .bind(tenant.as_uuid())
        .bind(warehouse.as_uuid())
        .bind(sku.as_uuid())
        .bind(direction)
        .bind(qty)
        .bind(amount)
        .bind(now)
        .execute(&pool)
        .await
        .unwrap();
    }

    let query = PgStockQueryRepository::new(pool.clone());
    let scope = BTreeSet::from([warehouse]);
    let clean = query
        .reconcile_stocks(tenant, &scope, None, now)
        .await
        .unwrap();
    assert!(clean.balanced, "{:?}", clean.issues);
    assert_eq!(clean.stocks_scanned, 1);
    assert_eq!(clean.flows_scanned, 1);

    sqlx::query("UPDATE stocks SET qty=11,total_amount=27 WHERE tenant_id=$1")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let drifted = query
        .reconcile_stocks(tenant, &scope, Some(warehouse), now)
        .await
        .unwrap();
    assert_eq!(drifted.quantity_issues, 1);
    assert_eq!(drifted.cost_issues, 1);
    assert_eq!(drifted.issues[0].difference, "1.0000");
    assert_eq!(drifted.issues[1].difference, "2.0000");
    assert_eq!(drifted.issues[0].sku_code, "SKU-RECON-PG");
}
