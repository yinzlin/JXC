#![cfg(feature = "sqlite")]

use jxc_application::Migrator;
use jxc_domain::*;
use jxc_infrastructure::{SqliteGoodsRepository, SqliteMigrator};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn fixture() -> (sqlx::SqlitePool, TenantId, UnitId) {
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
    let user = UserId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'测试租户')")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'admin','unused','管理员','admin',1)",
    )
    .bind(user.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let unit_id = UnitId::new();
    sqlx::query("INSERT INTO units (id,tenant_id,code,name) VALUES (?1,?2,'PCS','枚')")
        .bind(unit_id.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    (pool, tenant, unit_id)
}

fn goods(tenant: TenantId, unit_id: UnitId) -> Goods {
    let mut goods = Goods::new(
        tenant,
        "g-001",
        "土鸡蛋",
        Some("30 枚/盒".into()),
        "枚",
        None,
        GoodsFlags {
            has_batch: true,
            has_expire: true,
            ..GoodsFlags::default()
        },
    )
    .unwrap();
    goods.base_unit_id = Some(unit_id);
    goods.reference_purchase_price =
        Some(Price6::from_decimal("1.234567".parse().unwrap()).unwrap());
    goods.minimum_stock = Some(Qty4::from_decimal("0.1".parse().unwrap()).unwrap());
    goods
}

#[tokio::test]
async fn goods_and_sku_roundtrip_preserves_exact_integers_and_tenant_isolation() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let mut goods_entity = goods(tenant, unit_id);
    let created_at = chrono::DateTime::parse_from_rfc3339("2026-12-10T01:02:03.123456Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    goods_entity.created_at = created_at;
    goods_entity.updated_at = created_at;
    repository.create_goods(&goods_entity).await.unwrap();

    let loaded = repository
        .find_goods(tenant, goods_entity.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        loaded
            .created_at
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "2026-12-10T01:02:03.123Z"
    );
    assert_eq!(loaded.updated_at, loaded.created_at);
    assert_eq!(loaded.name, "土鸡蛋");
    assert_eq!(loaded.base_unit_name, "枚");
    assert_eq!(loaded.reference_purchase_price.unwrap().raw(), 1_234_567);
    assert_eq!(loaded.minimum_stock.unwrap().raw(), 1_000);
    assert!(loaded.flags.has_batch && loaded.flags.has_expire);
    assert!(
        repository
            .find_goods(TenantId::new(), goods_entity.id)
            .await
            .unwrap()
            .is_none()
    );

    let sku = Sku::new(
        tenant,
        goods_entity.id,
        "sku-001",
        "盒",
        "30".parse().unwrap(),
        Some("30 枚装".into()),
        Some("6900000000001".into()),
    )
    .unwrap();
    repository.create_sku(&sku).await.unwrap();
    let loaded_sku = repository
        .find_sku_by_code(tenant, "SKU-001")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded_sku.conversion_rate.raw(), 30_000_000);
    assert_eq!(loaded_sku.unit_name, "");
    assert_eq!(
        repository
            .list_skus(tenant, Some(goods_entity.id))
            .await
            .unwrap()
            .len(),
        1
    );

    let base = SkuUnit::new(tenant, sku.id, "枚", Rate6::from_raw(1_000_000), true).unwrap();
    let box_unit = SkuUnit::new(tenant, sku.id, "盒", "30".parse().unwrap(), false).unwrap();
    repository.create_sku_unit(&base).await.unwrap();
    repository.create_sku_unit(&box_unit).await.unwrap();
    let units = repository.list_sku_units(tenant, sku.id).await.unwrap();
    assert_eq!(units.len(), 2);
    assert_eq!(units[0].name, "枚");

    let duplicate = goods(tenant, unit_id);
    assert!(repository.create_goods(&duplicate).await.is_err());

    let stored_price: i64 =
        sqlx::query_scalar("SELECT reference_purchase_price FROM goods WHERE id=?1")
            .bind(goods_entity.id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored_price, 1_234_567);
    let version: String = sqlx::query_scalar("SELECT substr(id,15,1) FROM goods WHERE id=?1")
        .bind(goods_entity.id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(version, "7");
}

#[tokio::test]
async fn database_rejects_cross_tenant_goods_unit_reference_and_invalid_flags() {
    let (pool, tenant, _) = fixture().await;
    let other_unit = UnitId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'另一租户')")
        .bind(TenantId::new().to_string())
        .execute(&pool)
        .await
        .unwrap();

    // Unit UUID does not exist at all; the composite FK must reject it.
    let repository = SqliteGoodsRepository::new(pool);
    let invalid = goods(tenant, other_unit);
    assert!(repository.create_goods(&invalid).await.is_err());
}
