#![cfg(feature = "sqlite")]

use chrono::Utc;
use jxc_application::Migrator;
use jxc_domain::*;
use jxc_infrastructure::{SqliteAttributeRepository, SqliteMigrator};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};

async fn fixture() -> (SqlitePool, TenantId, GoodsId) {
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
        "G-ATTR",
        "属性测试商品",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'属性测试')")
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
        "INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES (?1,?2,?3,?4,?5)",
    )
    .bind(goods.id.to_string())
    .bind(tenant.to_string())
    .bind(&goods.goods_code)
    .bind(&goods.name)
    .bind(unit.to_string())
    .execute(&pool)
    .await
    .unwrap();
    (pool, tenant, goods.id)
}

fn definition(tenant: TenantId, version: &str) -> AttributeDefinition {
    AttributeDefinition::new(
        tenant,
        "SHELF_LIFE".into(),
        "保质期".into(),
        AttributeValueType::Text,
        version.into(),
        Utc::now() - chrono::Duration::hours(1),
        None,
        Some(4),
        Vec::new(),
        Some("sample".into()),
        None,
    )
    .unwrap()
}

#[tokio::test]
async fn sqlite_attribute_definitions_and_values_are_bounded_by_type_and_tenant() {
    let (pool, tenant, goods) = fixture().await;
    let repo = SqliteAttributeRepository::new(pool);
    let mut first = definition(tenant, "v1");
    repo.create_definition(&first).await.unwrap();

    let duplicate = definition(tenant, "v1");
    assert!(repo.create_definition(&duplicate).await.is_err());

    first.status = AttributeDefinitionStatus::Active;
    repo.update_definition(&first).await.unwrap();
    assert!(first.validate_value("ABCDE", Utc::now()).is_err());
    let value = GoodsAttributeValue::new(tenant, goods, &first, "  AB  ", Utc::now()).unwrap();
    repo.upsert_value(&value).await.unwrap();
    let values = repo.list_values(tenant, goods).await.unwrap();
    assert_eq!(values.len(), 1);
    assert_eq!(values[0].1.value, "AB");
    assert_eq!(values[0].0.industry_code.as_deref(), Some("sample"));

    let mut second = definition(tenant, "v2");
    repo.create_definition(&second).await.unwrap();
    second.status = AttributeDefinitionStatus::Active;
    repo.deactivate_other_versions(tenant, &second.code, second.id)
        .await
        .unwrap();
    repo.update_definition(&second).await.unwrap();
    let active = repo
        .list_definitions(
            tenant,
            Some(AttributeDefinitionStatus::Active),
            Some("sample"),
            10,
            0,
        )
        .await
        .unwrap();
    assert_eq!(active.total, 1);
    assert_eq!(active.items[0].version, "v2");
}
