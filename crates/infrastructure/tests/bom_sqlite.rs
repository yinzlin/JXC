#![cfg(feature = "sqlite")]

use std::str::FromStr;

use chrono::Utc;
use jxc_application::Migrator;
use jxc_domain::*;
use jxc_infrastructure::{SqliteBomRepository, SqliteMigrator};
use rust_decimal::Decimal;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};

async fn fixture() -> (SqlitePool, TenantId, GoodsId, GoodsId) {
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
    let parent = Goods::new(
        tenant,
        "G-BOM-PARENT",
        "BOM 父件",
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
        "G-BOM-MATERIAL",
        "BOM 子件",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();

    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'BOM 测试')")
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
    for goods in [&parent, &material] {
        sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id,is_bom_root) VALUES (?1,?2,?3,?4,?5,?6)")
            .bind(goods.id.to_string())
            .bind(tenant.to_string())
            .bind(&goods.goods_code)
            .bind(&goods.name)
            .bind(unit.to_string())
            .bind(i64::from(goods.flags.is_bom_root))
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
async fn sqlite_bom_versions_defaults_and_items_are_tenant_scoped() {
    let (pool, tenant, parent, material) = fixture().await;
    let repo = SqliteBomRepository::new(pool);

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
