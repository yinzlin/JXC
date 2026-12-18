#![cfg(feature = "postgres")]

mod support;

use std::str::FromStr;

use chrono::Utc;
use jxc_application::Migrator;
use jxc_domain::*;
use jxc_infrastructure::{PgBomRepository, PgMigrator};
use rust_decimal::Decimal;
use sqlx::PgPool;

async fn fixture() -> (PgPool, TenantId, GoodsId, GoodsId) {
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
    let parent = Goods::new(
        tenant,
        "G-BOM-PARENT-PG",
        "BOM 父件PG",
        None,
        "个",
        None,
        GoodsFlags {
            is_bom_root: true,
            ..GoodsFlags::default()
        },
    )
    .unwrap();
    let material = Goods::new(
        tenant,
        "G-BOM-MATERIAL-PG",
        "BOM 子件PG",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();

    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'BOM 测试PG')")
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
    for goods in [&parent, &material] {
        sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id,is_bom_root) VALUES ($1,$2,$3,$4,$5,$6)")
            .bind(goods.id.as_uuid())
            .bind(tenant.as_uuid())
            .bind(&goods.goods_code)
            .bind(&goods.name)
            .bind(unit.as_uuid())
            .bind(goods.flags.is_bom_root)
            .execute(&pool)
            .await
            .unwrap();
    }
    (pool, tenant, parent.id, material.id)
}

fn bom(tenant: TenantId, goods: GoodsId, version: &str, is_default: bool) -> Bom {
    Bom::new(
        tenant,
        goods,
        version.into(),
        is_default,
        Utc::now() - chrono::Duration::hours(1),
        None,
        None,
    )
    .unwrap()
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_bom_versions_defaults_and_items_are_tenant_scoped() {
    let (pool, tenant, parent, material) = fixture().await;
    let repo = PgBomRepository::new(pool);

    let first = bom(tenant, parent, "V1", true);
    repo.create(&first).await.unwrap();
    let duplicate = bom(tenant, parent, "V1", false);
    assert!(repo.create(&duplicate).await.is_err(), "同父件版本必须唯一");

    let mut second = bom(tenant, parent, "V2", false);
    repo.create(&second).await.unwrap();
    assert!(
        repo.update(&{
            let mut invalid = second.clone();
            invalid.is_default = true;
            invalid
        })
        .await
        .is_err(),
        "未清理旧默认版本时不得设置新默认"
    );

    repo.clear_default(tenant, parent, None).await.unwrap();
    second
        .update("V2".into(), true, true, second.effective_from, None, None)
        .unwrap();
    repo.update(&second).await.unwrap();
    let page = repo.list(tenant, Some(parent), None, 10, 0).await.unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.items.iter().filter(|item| item.is_default).count(), 1);
    assert!(
        page.items
            .iter()
            .find(|item| item.is_default)
            .is_some_and(|item| item.version == "V2")
    );

    let item = BomItem::new(
        tenant,
        first.id,
        material,
        Decimal::from_str("2.500000").unwrap(),
    )
    .unwrap();
    repo.add_item(&item).await.unwrap();
    let duplicate_item = BomItem::new(
        tenant,
        first.id,
        material,
        Decimal::from_str("3.000000").unwrap(),
    )
    .unwrap();
    assert!(repo.add_item(&duplicate_item).await.is_err());
    let items = repo.list_items(tenant, first.id).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].material_goods_id, material);
    assert_eq!(items[0].quantity, Decimal::from_str("2.5").unwrap());
}
