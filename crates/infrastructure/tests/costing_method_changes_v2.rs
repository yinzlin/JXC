#![cfg(feature = "sqlite")]

use chrono::{NaiveDate, Utc};
use jxc_application::{LedgerDirection, LedgerEntry, Migrator, StockLedger};
use jxc_domain::*;
use jxc_infrastructure::{SqliteCostingMethodChangeRepository, SqliteMigrator, SqliteStockLedger};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn fixture() -> (sqlx::SqlitePool, TenantId, WarehouseId, SkuId, UserId) {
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
    let user = UserId::new();
    let goods = Goods::new(
        tenant,
        "G-CMC",
        "变更测试商品",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let warehouse = Warehouse::new(tenant, "W-CMC".into(), "变更仓".into(), None).unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-CMC",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let now = Utc::now().to_rfc3339();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'变更测试')")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,created_at,updated_at) VALUES (?1,?2,'cmc-admin','x','管理员','admin',?3,?3)")
        .bind(user.to_string())
        .bind(tenant.to_string())
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,name) VALUES (?1,?2,'个')")
        .bind(unit.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES (?1,?2,'G-CMC','变更测试商品',?3)")
        .bind(goods.id.to_string())
        .bind(tenant.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-CMC','变更仓')")
        .bind(warehouse.id.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES (?1,?2,?3,'SKU-CMC',?4,1000000)")
        .bind(sku.id.to_string())
        .bind(tenant.to_string())
        .bind(goods.id.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
    (pool, tenant, warehouse.id, sku.id, user)
}

fn approved_change(
    tenant: TenantId,
    user: UserId,
    method: CostingMethod,
    date: NaiveDate,
) -> CostingMethodChange {
    let now = Utc::now();
    let requested =
        CostingMethodChange::request(tenant, user, method, date, "切换计价方法".into(), now)
            .unwrap();
    requested.decide(true, user, "同意".into(), now).unwrap()
}

#[tokio::test]
async fn change_repository_crud_cas_and_effective_date() {
    let (pool, tenant, _warehouse, _sku, user) = fixture().await;
    let repo = SqliteCostingMethodChangeRepository::new(pool.clone());
    let date = Utc::now().date_naive();

    assert!(
        repo.effective_method_on(tenant, date)
            .await
            .unwrap()
            .is_none()
    );

    let pending = CostingMethodChange::request(
        tenant,
        user,
        CostingMethod::Fifo,
        date,
        "期初切换".into(),
        Utc::now(),
    )
    .unwrap();
    repo.create(&pending).await.unwrap();
    assert!(repo.get(tenant, pending.id).await.unwrap().is_some());
    let list = repo.list(tenant, None, 50, 0).await.unwrap();
    assert_eq!(list.total, 1);
    assert_eq!(list.items[0].status, CostingMethodChangeStatus::Pending);
    // Pending 变更不应影响择法。
    assert!(
        repo.effective_method_on(tenant, date)
            .await
            .unwrap()
            .is_none()
    );

    let decision = pending
        .decide(true, user, "同意".into(), Utc::now())
        .unwrap();
    assert_eq!(repo.decide(tenant, &decision).await.unwrap(), 1);
    // 重复裁决 CAS 失败。
    assert_eq!(repo.decide(tenant, &decision).await.unwrap(), 0);
    assert_eq!(
        repo.effective_method_on(tenant, date).await.unwrap(),
        Some(CostingMethod::Fifo)
    );
    // 生效日前一天仍无变更。
    assert!(
        repo.effective_method_on(tenant, date - chrono::Duration::days(1))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn ledger_selects_method_by_bill_date() {
    let (pool, tenant, warehouse, sku, user) = fixture().await;
    // 基线：移动加权平均。
    sqlx::query("INSERT INTO system_settings (id,tenant_id,setting_key,value_json) VALUES (?1,?2,'inventory.costing_method','\"moving_average\"')")
        .bind(uuid::Uuid::now_v7().to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();

    let today = Utc::now().date_naive();
    let repo = SqliteCostingMethodChangeRepository::new(pool.clone());
    let change = approved_change(tenant, user, CostingMethod::Fifo, today);
    repo.create(&change).await.unwrap();
    repo.decide(tenant, &change).await.unwrap();

    let ledger = SqliteStockLedger::new(pool.clone());
    // 生效日前一天入库：仍用移动平均，不建成本层。
    post_receipt(
        &ledger,
        tenant,
        warehouse,
        sku,
        "bill-before",
        today - chrono::Duration::days(1),
    )
    .await;
    let layers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM cost_layers")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(layers, 0, "生效日前的单据不应建立成本层");

    // 生效日当天入库：使用 FIFO，建立成本层。
    post_receipt(&ledger, tenant, warehouse, sku, "bill-on", today).await;
    let layers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM cost_layers")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(layers, 1, "生效日当天的单据应建立 FIFO 成本层");
}

async fn post_receipt(
    ledger: &SqliteStockLedger,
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
