#![cfg(feature = "postgres")]

mod support;

use std::collections::BTreeSet;

use jxc_application::{ExpiryNotificationRepository, Migrator};
use jxc_domain::{Role, TenantId, UserId, WarehouseId};
use jxc_infrastructure::{PgExpiryNotificationRepository, PgMigrator};
use sqlx::PgPool;

async fn fixture() -> (PgPool, TenantId, WarehouseId, UserId) {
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
    let user = UserId::new();
    let unit = uuid::Uuid::now_v7();
    let goods = uuid::Uuid::now_v7();
    let warehouse = WarehouseId::new();
    let sku = uuid::Uuid::now_v7();
    let stock = uuid::Uuid::now_v7();
    let now = chrono::Utc::now();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG效期通知')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active,created_at,updated_at) \
         VALUES ($1,$2,'notify-pg','x','通知测试','admin',TRUE,$3,$3)",
    )
    .bind(user.as_uuid())
    .bind(tenant.as_uuid())
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,name) VALUES ($1,$2,'个')")
        .bind(unit)
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES ($1,$2,'G-NOTIFY','通知商品',$3)")
        .bind(goods)
        .bind(tenant.as_uuid())
        .bind(unit)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,'W-NOTIFY','通知仓')",
    )
    .bind(warehouse.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES ($1,$2,$3,'SKU-NOTIFY',$4,1)")
        .bind(sku)
        .bind(tenant.as_uuid())
        .bind(goods)
        .bind(unit)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO stocks \
         (id,tenant_id,warehouse_id,sku_id,batch_no,expire_date,qty,reserved_qty,avg_cost,total_amount,version,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,'PG-BATCH',$5,5,1,2,10,0,$6,$6)",
    )
    .bind(stock)
    .bind(tenant.as_uuid())
    .bind(warehouse.as_uuid())
    .bind(sku)
    .bind(now.date_naive() + chrono::Duration::days(5))
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    (pool, tenant, warehouse, user)
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_expiry_alert_scan_read_handle_config_and_idempotency() {
    let (pool, tenant, warehouse, user) = fixture().await;
    let repository = PgExpiryNotificationRepository::new(pool.clone());
    let warehouses = BTreeSet::from([warehouse]);
    let now = chrono::Utc::now();

    assert_eq!(repository.scan_expiry_alerts(now).await.unwrap(), 1);
    assert_eq!(
        repository
            .scan_expiry_alerts(now + chrono::Duration::seconds(1))
            .await
            .unwrap(),
        0
    );
    let (page, total) = repository
        .list_alerts(tenant, user, &warehouses, Some("open"), 20, 0)
        .await
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(page[0].quantity, "5.0000");
    assert_eq!(page[0].available_quantity, "4.0000");
    assert_eq!(page[0].sku_code, "SKU-NOTIFY");
    assert!(page[0].unread);
    let alert_id = page[0].id;
    let summary = repository
        .alert_summary(tenant, user, &warehouses)
        .await
        .unwrap();
    assert_eq!(summary.unread, 1);
    assert_eq!(summary.expiring_unread, 1);

    repository
        .mark_read(tenant, user, alert_id, &warehouses)
        .await
        .unwrap();
    let summary = repository
        .alert_summary(tenant, user, &warehouses)
        .await
        .unwrap();
    assert_eq!(summary.unread, 0);

    let handled = repository
        .handle_alert(
            tenant,
            user,
            alert_id,
            "PG 已通知优先使用",
            "pg-notify-handle-0001",
            &warehouses,
            now,
        )
        .await
        .unwrap();
    assert_eq!(handled.status, "handled");
    let replay = repository
        .handle_alert(
            tenant,
            user,
            alert_id,
            "重试不应覆盖",
            "pg-notify-handle-0001",
            &warehouses,
            now,
        )
        .await
        .unwrap();
    assert_eq!(replay.handle_remark, handled.handle_remark);
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE action='stock.expiry_alert_handled'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit_count, 1);

    let config = repository
        .save_webhook_config(
            tenant,
            user,
            true,
            "https://example.com/hook",
            Some("0123456789abcdef"),
            "pg-notify-webhook-0001",
            now,
        )
        .await
        .unwrap();
    assert!(config.enabled);
    assert_eq!(config.signing_secret, "0123456789abcdef");
    let replayed = repository
        .save_webhook_config(
            tenant,
            user,
            false,
            "https://changed.example.com/hook",
            None,
            "pg-notify-webhook-0001",
            now,
        )
        .await
        .unwrap();
    assert!(replayed.enabled);
    assert_eq!(replayed.endpoint_url, "https://example.com/hook");

    sqlx::query("UPDATE stocks SET expire_date='2020-01-01' WHERE tenant_id=$1")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        repository
            .scan_expiry_alerts(now + chrono::Duration::days(1))
            .await
            .unwrap(),
        1
    );
    let (page, _) = repository
        .list_alerts(tenant, user, &warehouses, Some("open"), 20, 0)
        .await
        .unwrap();
    assert_eq!(page[0].alert_type, "expired");
    assert_eq!(page[0].generation, 2);
    assert!(page[0].unread);

    let empty = BTreeSet::new();
    let hidden = repository
        .list_alerts(tenant, user, &empty, None, 20, 0)
        .await
        .unwrap();
    assert_eq!(hidden.1, 0);
    assert_eq!(Role::Admin.as_str(), "admin");
}
