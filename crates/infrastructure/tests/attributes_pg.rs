#![cfg(feature = "postgres")]

mod support;

use chrono::Utc;
use jxc_application::Migrator;
use jxc_domain::*;
use jxc_infrastructure::{PgAttributeRepository, PgMigrator};
use sqlx::PgPool;

async fn fixture() -> (PgPool, TenantId, GoodsId) {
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
    let goods = Goods::new(
        tenant,
        "G-ATTR-PG",
        "属性测试商品PG",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'属性测试PG')")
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
    sqlx::query(
        "INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(goods.id.as_uuid())
    .bind(tenant.as_uuid())
    .bind(&goods.goods_code)
    .bind(&goods.name)
    .bind(unit.as_uuid())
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
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_attribute_definitions_and_values_are_bounded_by_type_and_tenant() {
    let (pool, tenant, goods) = fixture().await;
    let repo = PgAttributeRepository::new(pool);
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
