#![cfg(feature = "postgres")]

mod support;

use chrono::{DateTime, NaiveDate, Utc};
use jxc_application::{LedgerDirection, LedgerEntry, Migrator, StockLedger};
use jxc_domain::*;
use jxc_infrastructure::{PgMigrator, PgMonthEndClosingRepository, PgStockLedger};
use sqlx::PgPool;

async fn fixture() -> (PgPool, TenantId, WarehouseId, SkuId, UserId) {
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
    let user = UserId::new();
    let goods = Goods::new(
        tenant,
        "G-MEC-PG",
        "月结测试商品PG",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let warehouse = Warehouse::new(tenant, "W-MEC-PG".into(), "月结仓PG".into(), None).unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-MEC-PG",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();

    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'月结测试PG')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO users (id,tenant_id,username,password_hash,display_name,role) VALUES ($1,$2,'mec-admin-pg','x','管理员','admin')")
        .bind(user.as_uuid())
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
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES ($1,$2,'G-MEC-PG','月结测试商品PG',$3)")
        .bind(goods.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,'W-MEC-PG','月结仓PG')",
    )
    .bind(warehouse.id.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES ($1,$2,$3,'SKU-MEC-PG',$4,1000000)")
        .bind(sku.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(goods.id.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO system_settings (id,tenant_id,setting_key,value_json) VALUES ($1,$2,'inventory.costing_method','\"monthly_average\"')")
        .bind(uuid::Uuid::now_v7())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    (pool, tenant, warehouse.id, sku.id, user)
}

#[allow(clippy::too_many_arguments)]
async fn post_flow(
    ledger: &PgStockLedger,
    tenant: TenantId,
    warehouse: WarehouseId,
    sku: SkuId,
    direction: LedgerDirection,
    quantity: Qty4,
    unit_cost: Price6,
    reference_id: &str,
    occurred_at: DateTime<Utc>,
) {
    let entry = LedgerEntry {
        tenant_id: tenant,
        warehouse_id: warehouse,
        sku_id: sku,
        batch_no: String::new(),
        expire_date: None,
        direction,
        movement_type: "month_end_test".into(),
        quantity,
        unit_cost,
        cost_override: None,
        cost_layer_id: None,
        allow_negative_stock: false,
        expired_release: false,
        released_reserved_quantity: Qty4::ZERO,
        reference_type: "month_end_test".into(),
        reference_id: reference_id.into(),
        bill_id: None,
        bill_detail_id: None,
        source_line_key: reference_id.into(),
        request_key: format!("request-{reference_id}"),
        occurred_at,
    };
    ledger.post(&entry).await.unwrap();
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_monthly_closing_revalues_once_and_reopen_reverses_adjustment() {
    let (pool, tenant, warehouse, sku, user) = fixture().await;
    let ledger = PgStockLedger::new(pool.clone());
    let repo = PgMonthEndClosingRepository::new(pool.clone());
    let day = |d| NaiveDate::from_ymd_opt(2026, 1, d).unwrap();
    let at = |d, h| day(d).and_hms_opt(h, 0, 0).unwrap().and_utc();

    post_flow(
        &ledger,
        tenant,
        warehouse,
        sku,
        LedgerDirection::In,
        "10".parse().unwrap(),
        "10".parse().unwrap(),
        "receipt-1",
        at(5, 10),
    )
    .await;
    post_flow(
        &ledger,
        tenant,
        warehouse,
        sku,
        LedgerDirection::Out,
        "5".parse().unwrap(),
        "10".parse().unwrap(),
        "issue-1",
        at(10, 10),
    )
    .await;
    post_flow(
        &ledger,
        tenant,
        warehouse,
        sku,
        LedgerDirection::In,
        "10".parse().unwrap(),
        "20".parse().unwrap(),
        "receipt-2",
        at(20, 10),
    )
    .await;

    let estimated: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_cost_flows \
         WHERE tenant_id=$1 AND direction='out' AND is_estimated=TRUE",
    )
    .bind(tenant.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(estimated, 1, "全月加权出库应先记暂估成本");

    let input = repo
        .load_calculation_input(tenant, "2026-01", warehouse, sku)
        .await
        .unwrap();
    assert_eq!(input.receipt_quantity, Qty4::from_raw(200_000));
    assert_eq!(input.receipt_amount, Money4::from_raw(3_000_000));
    assert_eq!(
        Money4::sum(input.issues.iter().map(|line| line.provisional_amount)).unwrap(),
        Money4::from_raw(500_000)
    );

    let result = MonthlyAverageCosting::close(input.clone()).unwrap();
    assert_eq!(result.final_average_cost, Price6::from_raw(15_000_000));
    assert_eq!(result.final_issue_amount, Money4::from_raw(750_000));
    assert_eq!(result.ending_amount_after, Money4::from_raw(2_250_000));
    assert_eq!(
        result.inventory_adjustment_amount,
        Money4::from_raw(-250_000)
    );
    assert_eq!(result.lines.len(), 1);
    assert_eq!(result.lines[0].adjustment_amount, Money4::from_raw(250_000));

    let now = Utc::now();
    let closing = MonthEndClosing::new(
        tenant,
        "2026-01".into(),
        warehouse,
        sku,
        &input,
        result,
        user,
        now,
    )
    .unwrap();
    repo.create(&closing).await.unwrap();
    assert!(repo.create(&closing).await.is_err(), "同一单不能被重复写入");
    assert_eq!(
        repo.active(tenant, "2026-01", warehouse, sku)
            .await
            .unwrap()
            .unwrap()
            .id,
        closing.id
    );
    let page = repo
        .list(tenant, Some("2026-01"), None, None, 50, 0)
        .await
        .unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].lines.len(), 1);

    let reviewed = closing.review(user, now).unwrap();
    assert_eq!(
        repo.transition(
            tenant,
            closing.id,
            closing.status,
            reviewed.status,
            user,
            None,
            now,
        )
        .await
        .unwrap(),
        1
    );
    assert_eq!(
        repo.transition(
            tenant,
            closing.id,
            closing.status,
            reviewed.status,
            user,
            None,
            now,
        )
        .await
        .unwrap(),
        0,
        "CAS 状态变更不能重复生效"
    );

    let batches = repo
        .load_batch_balances(tenant, warehouse, sku)
        .await
        .unwrap();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].quantity, Qty4::from_raw(150_000));
    let entry = LedgerEntry {
        tenant_id: tenant,
        warehouse_id: warehouse,
        sku_id: sku,
        batch_no: batches[0].batch_no.clone(),
        expire_date: None,
        direction: LedgerDirection::Adjust,
        movement_type: "month_end_adjust".into(),
        quantity: Qty4::ZERO,
        unit_cost: closing.final_average_cost,
        cost_override: None,
        cost_layer_id: None,
        allow_negative_stock: false,
        expired_release: false,
        released_reserved_quantity: Qty4::ZERO,
        reference_type: MONTH_END_REFERENCE_TYPE.into(),
        reference_id: closing.id.to_string(),
        bill_id: None,
        bill_detail_id: None,
        source_line_key: format!("adjust:{}", batches[0].batch_no),
        request_key: format!("month-end-adjust:{}:{}", closing.id, batches[0].batch_no),
        occurred_at: at(1, 0) + chrono::Duration::days(31),
    };
    ledger.post_month_end_adjustment(&entry).await.unwrap();
    ledger.post_month_end_adjustment(&entry).await.unwrap();

    let flow_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_cost_flows WHERE tenant_id=$1 AND closing_id=$2",
    )
    .bind(tenant.as_uuid())
    .bind(closing.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(flow_count, 1, "重复锁定不应产生重复调整流水");
    let flow_amount: i64 = sqlx::query_scalar(
        "SELECT (amount * 10000)::bigint FROM stock_cost_flows \
         WHERE tenant_id=$1 AND closing_id=$2",
    )
    .bind(tenant.as_uuid())
    .bind(closing.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(flow_amount, closing.inventory_adjustment_amount.raw());
    let stock_amount: i64 = sqlx::query_scalar(
        "SELECT (total_amount * 10000)::bigint FROM stocks \
         WHERE tenant_id=$1 AND warehouse_id=$2 AND sku_id=$3",
    )
    .bind(tenant.as_uuid())
    .bind(warehouse.as_uuid())
    .bind(sku.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stock_amount, closing.ending_amount_after.raw());

    let locked = reviewed.lock(user, now).unwrap();
    assert_eq!(
        repo.transition(
            tenant,
            closing.id,
            reviewed.status,
            locked.status,
            user,
            None,
            now,
        )
        .await
        .unwrap(),
        1
    );

    let reopened = locked.reopen(user, "重算差异".into(), now).unwrap();
    assert_eq!(
        repo.reopen(tenant, closing.id, user, "重算差异", now)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        repo.reopen(tenant, closing.id, user, "重算差异", now)
            .await
            .unwrap(),
        0,
        "反结账 CAS 不能重复生效"
    );
    assert_eq!(reopened.status, MonthEndClosingStatus::Reopened);
    assert_eq!(
        repo.get(tenant, closing.id).await.unwrap().unwrap().status,
        MonthEndClosingStatus::Reopened
    );
    assert!(
        repo.active(tenant, "2026-01", warehouse, sku)
            .await
            .unwrap()
            .is_none()
    );
    let reversed: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_cost_flows \
         WHERE tenant_id=$1 AND closing_id=$2 AND reversed=TRUE",
    )
    .bind(tenant.as_uuid())
    .bind(closing.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(reversed, 1, "反结账必须冲销调整流水");

    let recomputed = repo
        .load_calculation_input(tenant, "2026-01", warehouse, sku)
        .await
        .unwrap();
    assert_eq!(recomputed, input, "冲销后不能把原差异重复计入重算");
    let original_issue_amount: i64 = sqlx::query_scalar(
        "SELECT (f.amount * 10000)::bigint FROM stock_cost_flows f \
         JOIN stock_flows s ON s.id=f.stock_flow_id \
         WHERE f.tenant_id=$1 AND f.direction='out' AND s.reference_id='issue-1'",
    )
    .bind(tenant.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(original_issue_amount, 500_000, "原暂估流水不得被改写");

    let again = MonthEndClosing::new(
        tenant,
        "2026-01".into(),
        warehouse,
        sku,
        &recomputed,
        MonthlyAverageCosting::close(recomputed.clone()).unwrap(),
        user,
        now,
    )
    .unwrap();
    repo.create(&again).await.unwrap();
    assert_eq!(
        repo.active(tenant, "2026-01", warehouse, sku)
            .await
            .unwrap()
            .unwrap()
            .id,
        again.id,
        "反结账后必须允许重新计算月结"
    );
}
