#![cfg(feature = "postgres")]

mod support;

use std::str::FromStr;

use chrono::{DateTime, Duration, Utc};
use jxc_application::Migrator;
use jxc_domain::*;
use jxc_infrastructure::{PgMigrator, PgPriceListRepository};
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

async fn fixture() -> (PgPool, TenantId, SkuId, PartnerId) {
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
        "G-PRICE-PG",
        "价格表测试商品PG",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-PRICE-PG",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let partner = PartnerId::new();

    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'价格表测试PG')")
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
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES ($1,$2,'G-PRICE-PG','价格表测试商品PG',$3)")
        .bind(goods.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES ($1,$2,$3,'SKU-PRICE-PG',$4,1000000)")
        .bind(sku.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(goods.id.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO partners (id,tenant_id,kind,code,name,is_supplier,is_customer) VALUES ($1,$2,'customer','P-PRICE-PG','价格表客户PG',FALSE,TRUE)")
        .bind(partner.as_uuid())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO sku_units (id,tenant_id,sku_id,name,factor_to_base,is_base,active,created_at,updated_at) VALUES ($1,$2,$3,'个',1,TRUE,TRUE,now(),now())")
        .bind(Uuid::now_v7())
        .bind(tenant.as_uuid())
        .bind(sku.id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    (pool, tenant, sku.id, partner)
}

#[allow(clippy::too_many_arguments)]
async fn create_list(
    repo: &PgPriceListRepository,
    tenant: TenantId,
    sku: SkuId,
    code: &str,
    partner_id: Option<PartnerId>,
    partner_role: Option<PartnerRole>,
    channel: Option<&str>,
    priority: i32,
    effective_from: DateTime<Utc>,
    price: &str,
) -> PriceListId {
    let list = PriceList::new(
        tenant,
        code.into(),
        format!("{code} 价格表"),
        PriceListKind::Sales,
        partner_id,
        partner_role,
        channel.map(str::to_string),
        priority,
        effective_from,
        None,
        None,
    )
    .unwrap();
    let item = PriceListItem::new(tenant, list.id, sku, Decimal::from_str(price).unwrap()).unwrap();
    repo.create_list(&list).await.unwrap();
    repo.add_item(&item).await.unwrap();
    list.id
}

fn query(
    tenant: TenantId,
    sku: SkuId,
    partner: PartnerId,
    channel: Option<&str>,
    at: DateTime<Utc>,
) -> PriceListQuery {
    PriceListQuery {
        tenant_id: tenant,
        kind: PriceListKind::Sales,
        sku_id: sku,
        partner_id: partner,
        partner_role: PartnerRole::Customer,
        channel: channel.map(str::to_string),
        at,
    }
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_price_lists_resolve_by_scope_priority_and_snapshot_lines() {
    let (pool, tenant, sku, partner) = fixture().await;
    let repo = PgPriceListRepository::new(pool);
    let now = Utc::now();

    let general = create_list(
        &repo,
        tenant,
        sku,
        "GENERAL",
        None,
        None,
        None,
        1,
        now - chrono::Duration::hours(2),
        "10.500000",
    )
    .await;
    let partner_list = create_list(
        &repo,
        tenant,
        sku,
        "PARTNER",
        Some(partner),
        Some(PartnerRole::Customer),
        None,
        5,
        now - chrono::Duration::hours(1),
        "12.345678",
    )
    .await;
    create_list(
        &repo,
        tenant,
        sku,
        "VIP",
        None,
        None,
        Some("vip"),
        9,
        now - chrono::Duration::minutes(30),
        "14.250000",
    )
    .await;
    create_list(
        &repo,
        tenant,
        sku,
        "FUTURE",
        None,
        None,
        None,
        100,
        now + Duration::days(1),
        "99.000000",
    )
    .await;

    let vip_candidates = repo
        .resolve_candidates(&query(tenant, sku, partner, Some("vip"), now))
        .await
        .unwrap();
    assert_eq!(
        vip_candidates.len(),
        3,
        "通配价、往来单位价与渠道价都应入选"
    );
    let vip = PriceResolver::resolve(vip_candidates, now, "1".parse().unwrap()).unwrap();
    assert_eq!(vip.price, Decimal::from_str("14.25").unwrap());
    assert_eq!(vip.price_list_code.as_deref(), Some("VIP"));
    assert!(vip.rule.starts_with("channel:"));

    let default_candidates = repo
        .resolve_candidates(&query(tenant, sku, partner, None, now))
        .await
        .unwrap();
    assert_eq!(default_candidates.len(), 2, "无渠道输入不得命中渠道专属价");
    let default_resolution =
        PriceResolver::resolve(default_candidates, now, "1".parse().unwrap()).unwrap();
    assert_eq!(
        default_resolution.price,
        Decimal::from_str("12.345678").unwrap()
    );
    assert_eq!(
        default_resolution.price_list_code.as_deref(),
        Some("PARTNER")
    );

    let page = repo
        .list_lists(tenant, Some(PriceListKind::Sales), Some(true), 1, 0)
        .await
        .unwrap();
    assert_eq!(page.total, 4);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].code, "FUTURE");

    repo.delete_list(tenant, partner_list).await.unwrap();
    let conflict_from = now - Duration::hours(1);
    create_list(
        &repo,
        tenant,
        sku,
        "CONFLICT-A",
        None,
        None,
        None,
        5,
        conflict_from,
        "11.000000",
    )
    .await;
    create_list(
        &repo,
        tenant,
        sku,
        "CONFLICT-B",
        None,
        None,
        None,
        5,
        conflict_from,
        "13.000000",
    )
    .await;
    let conflict_candidates = repo
        .resolve_candidates(&query(tenant, sku, partner, None, now))
        .await
        .unwrap();
    assert!(
        PriceResolver::resolve(conflict_candidates, now, "1".parse().unwrap()).is_err(),
        "同优先级、同生效期且价格不同的候选必须冲突"
    );

    let order_id = Uuid::now_v7();
    let line_id = Uuid::now_v7();
    let first_snapshot = OrderPriceSnapshot {
        id: OrderPriceSnapshotId::new(),
        tenant_id: tenant,
        order_type: PriceListKind::Sales,
        order_id,
        line_id,
        source: PriceSource::PriceList,
        price_list_id: Some(general),
        price_list_code: Some("GENERAL".into()),
        price_list_name: Some("GENERAL 价格表".into()),
        rule: Some("all:priority=1".into()),
        resolved_price: Decimal::from_str("10.500000").unwrap(),
        resolved_at: now,
    };
    repo.save_order_price_snapshot(&first_snapshot)
        .await
        .unwrap();
    let replacement = OrderPriceSnapshot {
        id: OrderPriceSnapshotId::new(),
        resolved_price: Decimal::from_str("10.750000").unwrap(),
        ..first_snapshot.clone()
    };
    repo.save_order_price_snapshot(&replacement).await.unwrap();
    let snapshots = repo
        .order_price_snapshots(tenant, PriceListKind::Sales, order_id)
        .await
        .unwrap();
    assert_eq!(snapshots.len(), 1, "同一订单行只能保留一份价格快照");
    assert_eq!(snapshots[0].id, first_snapshot.id);
    assert_eq!(
        snapshots[0].resolved_price,
        Decimal::from_str("10.75").unwrap()
    );
    assert_eq!(snapshots[0].price_list_code.as_deref(), Some("GENERAL"));
}
