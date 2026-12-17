#![cfg(feature = "postgres")]

mod support;

use chrono::{NaiveDate, Utc};
use jxc_application::{LedgerDirection, LedgerEntry, Migrator, StockLedger};
use jxc_domain::*;
use jxc_infrastructure::{PgCostingMethodChangeRepository, PgMigrator, PgStockLedger};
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
        "G-CMC-PG",
        "变更测试商品PG",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let warehouse = Warehouse::new(tenant, "W-CMC-PG".into(), "变更仓PG".into(), None).unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-CMC-PG",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'变更测试PG')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO users (id,tenant_id,username,password_hash,display_name,role) VALUES ($1,$2,'cmc-admin-pg','x','管理员','admin')")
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
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES ($1,$2,'G-CMC-PG','变更测试商品PG',$3)")
        .bind(goods.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,'W-CMC-PG','变更仓PG')",
    )
    .bind(warehouse.id.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES ($1,$2,$3,'SKU-CMC-PG',$4,1000000)")
        .bind(sku.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(goods.id.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    (pool, tenant, warehouse.id, sku.id, user)
}

fn approved_change(
    tenant: TenantId,
    user: UserId,
    sku_id: Option<SkuId>,
    method: CostingMethod,
    date: NaiveDate,
) -> CostingMethodChange {
    let now = Utc::now();
    let requested = CostingMethodChange::request(
        tenant,
        user,
        method,
        sku_id,
        date,
        "切换计价方法".into(),
        now,
    )
    .unwrap();
    requested.decide(true, user, "同意".into(), now).unwrap()
}

fn approved_cancel(
    tenant: TenantId,
    user: UserId,
    sku_id: SkuId,
    date: NaiveDate,
) -> CostingMethodChange {
    let now = Utc::now();
    let requested =
        CostingMethodChange::cancel(tenant, user, sku_id, date, "取消覆盖".into(), now).unwrap();
    requested.decide(true, user, "同意".into(), now).unwrap()
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_change_repository_crud_cas_and_effective_date() {
    let (pool, tenant, _warehouse, _sku, user) = fixture().await;
    let repo = PgCostingMethodChangeRepository::new(pool.clone());
    let date = Utc::now().date_naive();

    assert!(
        repo.effective_method_on(tenant, None, date)
            .await
            .unwrap()
            .is_none()
    );

    let pending = CostingMethodChange::request(
        tenant,
        user,
        CostingMethod::Fifo,
        None,
        date,
        "期初切换".into(),
        Utc::now(),
    )
    .unwrap();
    repo.create(&pending).await.unwrap();
    assert!(repo.get(tenant, pending.id).await.unwrap().is_some());
    let list = repo.list(tenant, None, None, 50, 0).await.unwrap();
    assert_eq!(list.total, 1);
    assert_eq!(list.items[0].status, CostingMethodChangeStatus::Pending);
    assert!(
        repo.effective_method_on(tenant, None, date)
            .await
            .unwrap()
            .is_none()
    );

    let decision = pending
        .decide(true, user, "同意".into(), Utc::now())
        .unwrap();
    assert_eq!(repo.decide(tenant, &decision).await.unwrap(), 1);
    assert_eq!(repo.decide(tenant, &decision).await.unwrap(), 0);
    assert_eq!(
        repo.effective_method_on(tenant, None, date).await.unwrap(),
        Some(CostingMethod::Fifo)
    );
    assert!(
        repo.effective_method_on(tenant, None, date - chrono::Duration::days(1))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_ledger_selects_method_by_bill_date() {
    let (pool, tenant, warehouse, sku, user) = fixture().await;
    sqlx::query("INSERT INTO system_settings (id,tenant_id,setting_key,value_json) VALUES ($1,$2,'inventory.costing_method','\"moving_average\"')")
        .bind(uuid::Uuid::now_v7())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    let today = Utc::now().date_naive();
    let repo = PgCostingMethodChangeRepository::new(pool.clone());
    let change = approved_change(tenant, user, None, CostingMethod::Fifo, today);
    repo.create(&change).await.unwrap();
    repo.decide(tenant, &change).await.unwrap();

    let ledger = PgStockLedger::new(pool.clone());
    post_receipt(
        &ledger,
        tenant,
        warehouse,
        sku,
        "bill-before-pg",
        today - chrono::Duration::days(1),
    )
    .await;
    let layers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM cost_layers")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(layers, 0);

    post_receipt(&ledger, tenant, warehouse, sku, "bill-on-pg", today).await;
    let layers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM cost_layers")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(layers, 1);
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_sku_override_has_priority_and_cancel_falls_back() {
    let (pool, tenant, _warehouse, sku, user) = fixture().await;
    let repo = PgCostingMethodChangeRepository::new(pool.clone());
    let date = Utc::now().date_naive();

    let tenant_change = approved_change(tenant, user, None, CostingMethod::Fifo, date);
    let sku_change = approved_change(tenant, user, Some(sku), CostingMethod::Specific, date);
    repo.create(&tenant_change).await.unwrap();
    repo.decide(tenant, &tenant_change).await.unwrap();
    repo.create(&sku_change).await.unwrap();
    repo.decide(tenant, &sku_change).await.unwrap();

    assert_eq!(
        repo.effective_method_on(tenant, None, date).await.unwrap(),
        Some(CostingMethod::Fifo)
    );
    assert_eq!(
        repo.effective_method_on(tenant, Some(sku), date)
            .await
            .unwrap(),
        Some(CostingMethod::Specific),
        "SKU 覆盖应优先于租户级变更"
    );
    assert!(
        repo.has_effective_sku_override(tenant, sku, date)
            .await
            .unwrap()
    );
    let sku_page = repo.list(tenant, Some(sku), None, 50, 0).await.unwrap();
    assert_eq!(sku_page.total, 1);
    assert_eq!(sku_page.items[0].id, sku_change.id);

    let cancel_date = date + chrono::Duration::days(1);
    let cancel = approved_cancel(tenant, user, sku, cancel_date);
    repo.create(&cancel).await.unwrap();
    repo.decide(tenant, &cancel).await.unwrap();

    assert_eq!(
        repo.effective_method_on(tenant, Some(sku), date)
            .await
            .unwrap(),
        Some(CostingMethod::Specific),
        "取消生效前的历史方法不应改变"
    );
    assert_eq!(
        repo.effective_method_on(tenant, Some(sku), cancel_date)
            .await
            .unwrap(),
        Some(CostingMethod::Fifo),
        "取消生效后应回退租户级变更"
    );
    assert!(
        !repo
            .has_effective_sku_override(tenant, sku, cancel_date)
            .await
            .unwrap()
    );
    assert_eq!(
        repo.list(tenant, Some(sku), None, 50, 0)
            .await
            .unwrap()
            .total,
        2
    );
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_pending_changes_are_isolated_by_scope_and_tenant() {
    let (pool, tenant, _warehouse, sku, user) = fixture().await;
    let repo = PgCostingMethodChangeRepository::new(pool.clone());
    let date = Utc::now().date_naive();

    let tenant_pending = CostingMethodChange::request(
        tenant,
        user,
        CostingMethod::Fifo,
        None,
        date,
        "租户级申请".into(),
        Utc::now(),
    )
    .unwrap();
    let sku_pending = CostingMethodChange::request(
        tenant,
        user,
        CostingMethod::Specific,
        Some(sku),
        date,
        "SKU 级申请".into(),
        Utc::now(),
    )
    .unwrap();
    repo.create(&tenant_pending).await.unwrap();
    repo.create(&sku_pending).await.unwrap();

    assert!(repo.has_pending(tenant, None).await.unwrap());
    assert!(repo.has_pending(tenant, Some(sku)).await.unwrap());

    let duplicate_tenant = CostingMethodChange::request(
        tenant,
        user,
        CostingMethod::MovingAverage,
        None,
        date,
        "重复租户级申请".into(),
        Utc::now(),
    )
    .unwrap();
    assert!(
        repo.create(&duplicate_tenant).await.is_err(),
        "租户级与 SKU 级各自只允许一条 pending"
    );

    let other_tenant = TenantId::new();
    assert!(!repo.has_pending(other_tenant, None).await.unwrap());
    assert!(!repo.has_pending(other_tenant, Some(sku)).await.unwrap());
    assert_eq!(
        repo.list(other_tenant, None, None, 50, 0)
            .await
            .unwrap()
            .total,
        0
    );
    assert!(
        repo.effective_method_on(other_tenant, Some(sku), date)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_ledger_uses_sku_override_and_cancel_by_bill_date() {
    let (pool, tenant, warehouse, sku, user) = fixture().await;
    sqlx::query("INSERT INTO system_settings (id,tenant_id,setting_key,value_json) VALUES ($1,$2,'inventory.costing_method','\"moving_average\"')")
        .bind(uuid::Uuid::now_v7())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    let today = Utc::now().date_naive();
    let repo = PgCostingMethodChangeRepository::new(pool.clone());
    let tenant_change = approved_change(tenant, user, None, CostingMethod::Fifo, today);
    let sku_change = approved_change(tenant, user, Some(sku), CostingMethod::Specific, today);
    repo.create(&tenant_change).await.unwrap();
    repo.decide(tenant, &tenant_change).await.unwrap();
    repo.create(&sku_change).await.unwrap();
    repo.decide(tenant, &sku_change).await.unwrap();

    let cancel = approved_cancel(tenant, user, sku, today + chrono::Duration::days(1));
    repo.create(&cancel).await.unwrap();
    repo.decide(tenant, &cancel).await.unwrap();

    let ledger = PgStockLedger::new(pool.clone());
    post_receipt(&ledger, tenant, warehouse, sku, "sku-override-pg", today).await;
    post_receipt(
        &ledger,
        tenant,
        warehouse,
        sku,
        "sku-cancel-pg",
        today + chrono::Duration::days(1),
    )
    .await;

    let methods: Vec<String> = sqlx::query_scalar(
        "SELECT method FROM stock_cost_flows \
         WHERE tenant_id=$1 AND sku_id=$2 AND direction='in' ORDER BY occurred_at",
    )
    .bind(tenant.as_uuid())
    .bind(sku.as_uuid())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        methods,
        vec!["specific", "fifo"],
        "单据应按当日生效的 SKU 覆盖或回退方法记账，历史流水不重算"
    );
}

async fn post_receipt(
    ledger: &PgStockLedger,
    tenant: TenantId,
    warehouse: WarehouseId,
    sku: SkuId,
    key: &str,
    on_date: NaiveDate,
) {
    let occurred_at = on_date.and_hms_opt(10, 0, 0).unwrap().and_utc();
    let entry = LedgerEntry {
        tenant_id: tenant,
        warehouse_id: warehouse,
        sku_id: sku,
        batch_no: String::new(),
        expire_date: None,
        direction: LedgerDirection::In,
        movement_type: "purchase_receipt".into(),
        quantity: "10".parse().unwrap(),
        unit_cost: "2".parse().unwrap(),
        cost_override: None,
        cost_layer_id: None,
        allow_negative_stock: false,
        expired_release: false,
        released_reserved_quantity: Qty4::ZERO,
        reference_type: "test_bill".into(),
        reference_id: key.into(),
        bill_id: None,
        bill_detail_id: None,
        source_line_key: key.into(),
        request_key: format!("request-{key}"),
        occurred_at,
    };
    ledger.post(&entry).await.unwrap();
}
