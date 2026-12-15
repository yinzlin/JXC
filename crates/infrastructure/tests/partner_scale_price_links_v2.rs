#![cfg(feature = "sqlite")]

use chrono::Utc;
use jxc_application::{
    MasterDataWritePort, Migrator, PriceStrategyWritePort, ProductPartnerLinkWritePort,
    ScaleWritePort,
};
use jxc_domain::*;
use jxc_infrastructure::{
    SqliteCatalogRepository, SqliteCatalogWriter, SqliteGoodsRepository, SqliteMasterDataWriter,
    SqliteMigrator, SqlitePriceStrategyRepository, SqlitePriceStrategyWriter, SqliteScaleStore,
};
use rust_decimal::Decimal;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

struct Fixture {
    pool: sqlx::SqlitePool,
    tenant: TenantId,
    product: ProductId,
    partner: PartnerId,
    device: ScaleDevice,
}

async fn fixture() -> Fixture {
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
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'三类关联测试')")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let product = Product::new(
        tenant,
        "OLD-LINK-001".into(),
        "旧商品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    SqliteMasterDataWriter::new(pool.clone())
        .create_product(&product, UserId::new(), "legacy-product-for-three-links")
        .await
        .unwrap();
    let partner = Partner::new(
        tenant,
        PartnerKind::Supplier,
        "SUP-LINK-001".into(),
        "供应商".into(),
        None,
        None,
    )
    .unwrap();
    sqlx::query("INSERT INTO partners (id,tenant_id,kind,is_supplier,is_customer,code,name) VALUES (?1,?2,'supplier',1,0,?3,?4)")
        .bind(partner.id.to_string())
        .bind(tenant.to_string())
        .bind(&partner.code)
        .bind(&partner.name)
        .execute(&pool)
        .await
        .unwrap();
    let device = ScaleDevice::new(
        tenant,
        None,
        "SCALE-LINK".into(),
        "关联测试秤".into(),
        ScaleRule {
            prefix: "22".into(),
            plu_length: 5,
            value_kind: ScaleValueKind::Weight,
            value_digits: 5,
            value_decimal_places: 3,
            check_digit: false,
        },
    )
    .unwrap();
    SqliteScaleStore::new(pool.clone())
        .create_device(&device, "scale-device-for-three-links")
        .await
        .unwrap();
    Fixture {
        pool,
        tenant,
        product: product.id,
        partner: partner.id,
        device,
    }
}

async fn create_link(fixture: &Fixture, suffix: &str) -> ProductPartnerLink {
    let link = ProductPartnerLink::new(
        fixture.tenant,
        fixture.product,
        Some(fixture.partner),
        PartnerRole::Supplier,
        Some("供应商商品名".into()),
        Some(format!("SUP-{suffix}")),
    )
    .unwrap();
    SqliteCatalogWriter::new(fixture.pool.clone())
        .create(&link, UserId::new(), &format!("partner-link-{suffix}"))
        .await
        .unwrap()
}

async fn create_scale_device(fixture: &Fixture, code: &str) -> ScaleDevice {
    let device = ScaleDevice::new(
        fixture.tenant,
        None,
        code.into(),
        "第二台关联测试秤".into(),
        ScaleRule {
            prefix: "24".into(),
            plu_length: 5,
            value_kind: ScaleValueKind::Weight,
            value_digits: 5,
            value_decimal_places: 3,
            check_digit: false,
        },
    )
    .unwrap();
    SqliteScaleStore::new(fixture.pool.clone())
        .create_device(&device, &format!("device-{code}"))
        .await
        .unwrap()
}

async fn create_scale_code(
    fixture: &Fixture,
    suffix: &str,
    device_id: ScaleDeviceId,
    plu: &str,
) -> ProductScaleCode {
    let code =
        ProductScaleCode::new(fixture.tenant, device_id, fixture.product, plu.into()).unwrap();
    SqliteScaleStore::new(fixture.pool.clone())
        .create_product_scale_code(&code, UserId::new(), &format!("scale-code-{suffix}"))
        .await
        .unwrap()
}

async fn create_price_strategy(fixture: &Fixture, suffix: &str) -> PriceStrategy {
    let strategy = PriceStrategy::new(
        fixture.tenant,
        PriceStrategyKind::Purchase,
        fixture.product,
        Some(fixture.partner),
        Some(PartnerRole::Supplier),
        Decimal::new(12500, 4),
        Utc::now(),
        None,
        Some("历史进价".into()),
    )
    .unwrap();
    SqlitePriceStrategyWriter::new(fixture.pool.clone())
        .create_strategy(
            &strategy,
            UserId::new(),
            &format!("price-strategy-{suffix}"),
        )
        .await
        .unwrap()
}

async fn legacy_records(
    fixture: &Fixture,
    suffix: &str,
) -> (ProductPartnerLink, ProductScaleCode, PriceStrategy) {
    let link = create_link(fixture, suffix).await;
    let code = create_scale_code(fixture, suffix, fixture.device.id, "10001").await;
    let strategy = create_price_strategy(fixture, suffix).await;
    (link, code, strategy)
}

async fn create_goods_sku(fixture: &Fixture, suffix: &str) -> (Goods, Sku) {
    let goods = Goods::new(
        fixture.tenant,
        format!("G-{suffix}"),
        "关联物料",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let sku = Sku::new(
        fixture.tenant,
        goods.id,
        format!("SKU-{suffix}"),
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let repo = SqliteGoodsRepository::new(fixture.pool.clone());
    repo.create_goods(&goods).await.unwrap();
    repo.create_sku(&sku).await.unwrap();
    (goods, sku)
}

#[tokio::test]
async fn binding_backfills_existing_and_new_partner_scale_price_links() {
    let fixture = fixture().await;
    let (link, code, strategy) = legacy_records(&fixture, "before").await;
    let catalog = SqliteCatalogRepository::new(fixture.pool.clone());
    let scale = SqliteScaleStore::new(fixture.pool.clone());
    let prices = SqlitePriceStrategyRepository::new(fixture.pool.clone());

    assert_eq!(
        catalog
            .product_partner_link(fixture.tenant, link.id)
            .await
            .unwrap()
            .unwrap()
            .goods_id,
        None
    );
    assert_eq!(
        scale
            .product_scale_code(fixture.tenant, code.id)
            .await
            .unwrap()
            .unwrap()
            .sku_id,
        None
    );
    assert_eq!(
        prices
            .find(fixture.tenant, strategy.id)
            .await
            .unwrap()
            .unwrap()
            .sku_id,
        None
    );

    let (goods, sku) = create_goods_sku(&fixture, "THREE-LINK").await;
    SqliteGoodsRepository::new(fixture.pool.clone())
        .bind_product_sku(fixture.tenant, fixture.product, sku.id, Utc::now())
        .await
        .unwrap();

    assert_eq!(
        catalog
            .product_partner_link(fixture.tenant, link.id)
            .await
            .unwrap()
            .unwrap()
            .goods_id,
        Some(goods.id)
    );
    assert_eq!(
        scale
            .product_scale_code(fixture.tenant, code.id)
            .await
            .unwrap()
            .unwrap()
            .sku_id,
        Some(sku.id)
    );
    assert_eq!(
        prices
            .find(fixture.tenant, strategy.id)
            .await
            .unwrap()
            .unwrap()
            .sku_id,
        Some(sku.id)
    );

    let new_link = create_link(&fixture, "after").await;
    let second_device = create_scale_device(&fixture, "SCALE-LINK-2").await;
    let new_code = create_scale_code(&fixture, "after", second_device.id, "10002").await;
    let new_strategy = create_price_strategy(&fixture, "after").await;
    assert_eq!(new_link.goods_id, Some(goods.id));
    assert_eq!(new_code.sku_id, Some(sku.id));
    assert_eq!(new_strategy.sku_id, Some(sku.id));
    assert_eq!(new_link.product_id, fixture.product);
    assert_eq!(new_code.product_id, fixture.product);
    assert_eq!(new_strategy.product_id, fixture.product);

    let replay_request = ProductPartnerLink::new(
        fixture.tenant,
        fixture.product,
        Some(fixture.partner),
        PartnerRole::Supplier,
        Some("重放请求不应覆盖原记录".into()),
        Some("SUP-REPLAY-IGNORED".into()),
    )
    .unwrap();
    let replayed = SqliteCatalogWriter::new(fixture.pool.clone())
        .create(&replay_request, UserId::new(), "partner-link-after")
        .await
        .unwrap();
    assert_eq!(replayed.id, new_link.id);
    assert_eq!(replayed.goods_id, Some(goods.id));
    assert_eq!(replayed.product_code, new_link.product_code);

    let order_link = catalog
        .product_partner_link_for_order(
            fixture.tenant,
            fixture.product,
            fixture.partner,
            PartnerRole::Supplier,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(order_link.goods_id, Some(goods.id));
    let by_plu = scale
        .scale_code_by_plu(fixture.tenant, fixture.device.id, "10001")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(by_plu.product_id, fixture.product);
    assert_eq!(by_plu.sku_id, Some(sku.id));
}

#[tokio::test]
async fn migration_0037_backfills_existing_bound_records() {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    let migrator = sqlx::migrate!("../../migrations-v2/sqlite");
    migrator.run_to(36, &pool).await.unwrap();

    let tenant = TenantId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'0037 迁移测试')")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let product = Product::new(
        tenant,
        "OLD-MIG-0037".into(),
        "迁移商品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO products (id,tenant_id,sku,name,unit,base_unit_id) VALUES (?1,?2,'OLD-MIG-0037','迁移商品','件',?3)",
    )
    .bind(product.id.to_string())
    .bind(tenant.to_string())
    .bind(product.base_unit_id.to_string())
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO product_units (id,tenant_id,product_id,name,factor_to_base,is_base) VALUES (?1,?2,?3,'件','1',1)",
    )
    .bind(product.base_unit_id.to_string())
    .bind(tenant.to_string())
    .bind(product.id.to_string())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let partner = Partner::new(
        tenant,
        PartnerKind::Supplier,
        "SUP-MIG-0037".into(),
        "迁移供应商".into(),
        None,
        None,
    )
    .unwrap();
    sqlx::query("INSERT INTO partners (id,tenant_id,kind,is_supplier,is_customer,code,name) VALUES (?1,?2,'supplier',1,0,?3,?4)")
        .bind(partner.id.to_string())
        .bind(tenant.to_string())
        .bind(&partner.code)
        .bind(&partner.name)
        .execute(&pool)
        .await
        .unwrap();
    let device = ScaleDevice::new(
        tenant,
        None,
        "SCALE-MIG-0037".into(),
        "迁移秤".into(),
        ScaleRule {
            prefix: "23".into(),
            plu_length: 5,
            value_kind: ScaleValueKind::Weight,
            value_digits: 5,
            value_decimal_places: 3,
            check_digit: false,
        },
    )
    .unwrap();
    sqlx::query(
        "INSERT INTO scale_devices (id,tenant_id,code,name,barcode_prefix,plu_length,value_kind,value_digits,value_decimal_places,check_digit) VALUES (?1,?2,?3,?4,'23',5,'weight',5,3,0)",
    )
    .bind(device.id.to_string())
    .bind(tenant.to_string())
    .bind(&device.code)
    .bind(&device.name)
    .execute(&pool)
    .await
    .unwrap();

    let goods = Goods::new(
        tenant,
        "G-MIG-0037",
        "迁移物料",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-MIG-0037",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let goods_repo = SqliteGoodsRepository::new(pool.clone());
    goods_repo.create_goods(&goods).await.unwrap();
    goods_repo.create_sku(&sku).await.unwrap();

    let now = Utc::now().to_rfc3339();
    let link_id = ProductPartnerLinkId::new();
    let code_id = ProductScaleCodeId::new();
    let strategy_id = PriceStrategyId::new();
    sqlx::query(
        "INSERT INTO product_partner_links (id,tenant_id,product_id,partner_id,partner_role,product_name,product_code,active,created_at,updated_at) VALUES (?1,?2,?3,?4,'supplier','迁移供应商商品','MIG-0037',1,?5,?5)",
    )
    .bind(link_id.to_string())
    .bind(tenant.to_string())
    .bind(product.id.to_string())
    .bind(partner.id.to_string())
    .bind(&now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO product_scale_codes (id,tenant_id,scale_device_id,product_id,plu,active,created_at,updated_at) VALUES (?1,?2,?3,?4,'20001',1,?5,?5)",
    )
    .bind(code_id.to_string())
    .bind(tenant.to_string())
    .bind(device.id.to_string())
    .bind(product.id.to_string())
    .bind(&now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO price_strategies (id,tenant_id,kind,product_id,partner_id,partner_role,price,effective_from,active,created_at,updated_at) VALUES (?1,?2,'purchase',?3,?4,'supplier','12.50',?5,1,?5,?5)",
    )
    .bind(strategy_id.to_string())
    .bind(tenant.to_string())
    .bind(product.id.to_string())
    .bind(partner.id.to_string())
    .bind(&now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO product_sku_bindings (tenant_id,product_id,sku_id,created_at) VALUES (?1,?2,?3,?4)",
    )
    .bind(tenant.to_string())
    .bind(product.id.to_string())
    .bind(sku.id.to_string())
    .bind(&now)
    .execute(&pool)
    .await
    .unwrap();

    migrator.run(&pool).await.unwrap();
    let linked_goods: Option<String> = sqlx::query_scalar(
        "SELECT goods_id FROM product_partner_links WHERE tenant_id=?1 AND id=?2",
    )
    .bind(tenant.to_string())
    .bind(link_id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    let linked_plu_sku: Option<String> =
        sqlx::query_scalar("SELECT sku_id FROM product_scale_codes WHERE tenant_id=?1 AND id=?2")
            .bind(tenant.to_string())
            .bind(code_id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    let linked_price_sku: Option<String> =
        sqlx::query_scalar("SELECT sku_id FROM price_strategies WHERE tenant_id=?1 AND id=?2")
            .bind(tenant.to_string())
            .bind(strategy_id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(linked_goods.as_deref(), Some(goods.id.to_string().as_str()));
    assert_eq!(linked_plu_sku.as_deref(), Some(sku.id.to_string().as_str()));
    assert_eq!(
        linked_price_sku.as_deref(),
        Some(sku.id.to_string().as_str())
    );
}

#[tokio::test]
async fn ensure_default_product_sku_is_atomic_idempotent_and_copies_image_once() {
    let fixture = fixture().await;
    let repo = SqliteGoodsRepository::new(fixture.pool.clone());
    let long_spec = "规".repeat(1000);
    sqlx::query(
        "UPDATE products SET image_url='data:image/png;base64,OLD', specification=?3 WHERE tenant_id=?1 AND id=?2",
    )
    .bind(fixture.tenant.to_string())
    .bind(fixture.product.to_string())
    .bind(&long_spec)
    .execute(&fixture.pool)
    .await
    .unwrap();

    let first = repo
        .ensure_default_product_sku(fixture.tenant, fixture.product, Utc::now())
        .await
        .unwrap();
    let second = repo
        .ensure_default_product_sku(fixture.tenant, fixture.product, Utc::now())
        .await
        .unwrap();
    assert_eq!(first.sku_id, second.sku_id);
    let goods_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM goods WHERE tenant_id=?1")
        .bind(fixture.tenant.to_string())
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    let sku_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM skus WHERE tenant_id=?1")
        .bind(fixture.tenant.to_string())
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!((goods_count, sku_count), (1, 1));
    let goods = repo
        .find_sku(fixture.tenant, first.sku_id)
        .await
        .unwrap()
        .unwrap();
    let goods = repo
        .find_goods(fixture.tenant, goods.goods_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        goods.image_url.as_deref(),
        Some("data:image/png;base64,OLD")
    );
    assert_eq!(goods.base_unit_name, "件");
    assert_eq!(goods.spec_base, Some(long_spec));
    let sku_unit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sku_units WHERE tenant_id=?1 AND sku_id=?2 AND is_base=1",
    )
    .bind(fixture.tenant.to_string())
    .bind(first.sku_id.to_string())
    .fetch_one(&fixture.pool)
    .await
    .unwrap();
    assert_eq!(sku_unit_count, 1);

    sqlx::query("UPDATE products SET image_url='NEW' WHERE tenant_id=?1 AND id=?2")
        .bind(fixture.tenant.to_string())
        .bind(fixture.product.to_string())
        .execute(&fixture.pool)
        .await
        .unwrap();
    repo.bind_product_sku(fixture.tenant, fixture.product, first.sku_id, Utc::now())
        .await
        .unwrap();
    let goods = repo
        .find_goods(fixture.tenant, goods.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        goods.image_url.as_deref(),
        Some("data:image/png;base64,OLD")
    );
}

#[tokio::test]
async fn order_link_resolves_same_goods_and_prefers_source_product() {
    let fixture = fixture().await;
    let other_product = Product::new(
        fixture.tenant,
        "OLD-LINK-002".into(),
        "同物料旧商品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    SqliteMasterDataWriter::new(fixture.pool.clone())
        .create_product(&other_product, UserId::new(), "legacy-product-same-goods")
        .await
        .unwrap();
    let other_link = ProductPartnerLink::new(
        fixture.tenant,
        other_product.id,
        Some(fixture.partner),
        PartnerRole::Supplier,
        Some("同物料供应商名称".into()),
        Some("SUP-SAME-GOODS".into()),
    )
    .unwrap();
    SqliteCatalogWriter::new(fixture.pool.clone())
        .create(&other_link, UserId::new(), "same-goods-link")
        .await
        .unwrap();
    let (goods, sku) = create_goods_sku(&fixture, "ORDER-GOODS").await;
    let second_sku = Sku::new(
        fixture.tenant,
        goods.id,
        "SKU-ORDER-GOODS-2",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let repo = SqliteGoodsRepository::new(fixture.pool.clone());
    repo.create_sku(&second_sku).await.unwrap();
    repo.bind_product_sku(fixture.tenant, other_product.id, sku.id, Utc::now())
        .await
        .unwrap();
    repo.bind_product_sku(fixture.tenant, fixture.product, second_sku.id, Utc::now())
        .await
        .unwrap();

    let resolved = SqliteCatalogRepository::new(fixture.pool.clone())
        .product_partner_link_for_order(
            fixture.tenant,
            fixture.product,
            fixture.partner,
            PartnerRole::Supplier,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(resolved.product_id, other_product.id);
    assert_eq!(resolved.goods_id, Some(goods.id));
    assert_eq!(resolved.product_name.as_deref(), Some("同物料供应商名称"));
    let catalog = SqliteCatalogRepository::new(fixture.pool.clone());
    let shared_page = catalog
        .product_partner_links(
            fixture.tenant,
            Some(fixture.product),
            Some(fixture.partner),
            Some(PartnerRole::Supplier),
            Pagination {
                limit: 20,
                offset: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(shared_page.total, 1);
    assert_eq!(shared_page.items[0].id, other_link.id);

    create_link(&fixture, "direct-order").await;
    let resolved = SqliteCatalogRepository::new(fixture.pool.clone())
        .product_partner_link_for_order(
            fixture.tenant,
            fixture.product,
            fixture.partner,
            PartnerRole::Supplier,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(resolved.product_id, fixture.product);
    assert_eq!(resolved.product_code.as_deref(), Some("SUP-direct-order"));
}

#[tokio::test]
async fn migration_0038_backfills_only_missing_goods_images() {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    let migrator = sqlx::migrate!("../../migrations-v2/sqlite");
    migrator.run_to(37, &pool).await.unwrap();
    let tenant = TenantId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'0038 图片迁移')")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();

    let mut tx = pool.begin().await.unwrap();
    let mut product_ids = Vec::new();
    for code in ["IMG-OLD-1", "IMG-OLD-2"] {
        let product = Product::new(tenant, code.into(), code.into(), None, "件".into()).unwrap();
        sqlx::query(
            "INSERT INTO products (id,tenant_id,sku,name,unit,base_unit_id,image_url) VALUES (?1,?2,?3,?3,'件',?4,?5)",
        )
        .bind(product.id.to_string())
        .bind(tenant.to_string())
        .bind(code)
        .bind(product.base_unit_id.to_string())
        .bind(format!("image-{code}"))
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO product_units (id,tenant_id,product_id,name,factor_to_base,is_base) VALUES (?1,?2,?3,'件','1',1)",
        )
        .bind(product.base_unit_id.to_string())
        .bind(tenant.to_string())
        .bind(product.id.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
        product_ids.push(product.id);
    }
    tx.commit().await.unwrap();

    let goods_repo = SqliteGoodsRepository::new(pool.clone());
    let goods = Goods::new(
        tenant,
        "G-IMAGE-MIG",
        "空图物料",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let protected = Goods::new(
        tenant,
        "G-IMAGE-KEEP",
        "已有图物料",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-IMAGE-MIG",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let protected_sku = Sku::new(
        tenant,
        protected.id,
        "SKU-IMAGE-KEEP",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    goods_repo.create_goods(&goods).await.unwrap();
    goods_repo.create_goods(&protected).await.unwrap();
    goods_repo.create_sku(&sku).await.unwrap();
    goods_repo.create_sku(&protected_sku).await.unwrap();
    sqlx::query("UPDATE goods SET image_url='KEEP' WHERE tenant_id=?1 AND id=?2")
        .bind(tenant.to_string())
        .bind(protected.id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let now = Utc::now().to_rfc3339();
    for (product, sku) in [(product_ids[0], sku.id), (product_ids[1], protected_sku.id)] {
        sqlx::query(
            "INSERT INTO product_sku_bindings (tenant_id,product_id,sku_id,created_at) VALUES (?1,?2,?3,?4)",
        )
        .bind(tenant.to_string())
        .bind(product.to_string())
        .bind(sku.to_string())
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
    }

    migrator.run(&pool).await.unwrap();
    let migrated: Option<String> =
        sqlx::query_scalar("SELECT image_url FROM goods WHERE tenant_id=?1 AND id=?2")
            .bind(tenant.to_string())
            .bind(goods.id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    let kept: Option<String> =
        sqlx::query_scalar("SELECT image_url FROM goods WHERE tenant_id=?1 AND id=?2")
            .bind(tenant.to_string())
            .bind(protected.id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(migrated.as_deref(), Some("image-IMG-OLD-1"));
    assert_eq!(kept.as_deref(), Some("KEEP"));

    let oversized = "x".repeat(4_000_001);
    sqlx::query("UPDATE products SET image_url=?3 WHERE tenant_id=?1 AND id=?2")
        .bind(tenant.to_string())
        .bind(product_ids[0].to_string())
        .bind(oversized)
        .execute(&pool)
        .await
        .unwrap();
    // 模拟后续绑定回填：超限图片应被条件排除，不能违反 goods CHECK。
    sqlx::query("UPDATE goods SET image_url=NULL WHERE tenant_id=?1 AND id=?2")
        .bind(tenant.to_string())
        .bind(goods.id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let repo = SqliteGoodsRepository::new(pool.clone());
    repo.bind_product_sku(tenant, product_ids[0], sku.id, Utc::now())
        .await
        .unwrap();
    let after = repo.find_goods(tenant, goods.id).await.unwrap().unwrap();
    assert_eq!(after.image_url, None);
}

#[tokio::test]
async fn database_rejects_cross_tenant_partner_scale_price_links() {
    let fixture = fixture().await;
    let other = TenantId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'其他租户')")
        .bind(other.to_string())
        .execute(&fixture.pool)
        .await
        .unwrap();
    let goods = Goods::new(
        other,
        "G-OTHER-0037",
        "其他租户物料",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name) VALUES (?1,?2,?3,?4)")
        .bind(goods.id.to_string())
        .bind(other.to_string())
        .bind(&goods.goods_code)
        .bind(&goods.name)
        .execute(&fixture.pool)
        .await
        .unwrap();
    let sku = Sku::new(
        other,
        goods.id,
        "SKU-OTHER-0037",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,conversion_rate) VALUES (?1,?2,?3,?4,1000000)")
        .bind(sku.id.to_string())
        .bind(other.to_string())
        .bind(goods.id.to_string())
        .bind(&sku.sku_code)
        .execute(&fixture.pool)
        .await
        .unwrap();
    let now = Utc::now().to_rfc3339();

    let link_id = ProductPartnerLinkId::new();
    let invalid_link = sqlx::query(
        "INSERT INTO product_partner_links (id,tenant_id,product_id,partner_id,partner_role,product_name,active,created_at,updated_at,goods_id) VALUES (?1,?2,?3,?4,'supplier','跨租户',1,?5,?5,?6)",
    )
    .bind(link_id.to_string())
    .bind(fixture.tenant.to_string())
    .bind(fixture.product.to_string())
    .bind(fixture.partner.to_string())
    .bind(&now)
    .bind(goods.id.to_string())
    .execute(&fixture.pool)
    .await;
    assert!(invalid_link.is_err(), "跨租户 goods_id 必须被拒绝");

    let invalid_scale = sqlx::query(
        "INSERT INTO product_scale_codes (id,tenant_id,scale_device_id,product_id,plu,active,created_at,updated_at,sku_id) VALUES (?1,?2,?3,?4,'30001',1,?5,?5,?6)",
    )
    .bind(ProductScaleCodeId::new().to_string())
    .bind(fixture.tenant.to_string())
    .bind(fixture.device.id.to_string())
    .bind(fixture.product.to_string())
    .bind(&now)
    .bind(sku.id.to_string())
    .execute(&fixture.pool)
    .await;
    assert!(invalid_scale.is_err(), "跨租户 PLU sku_id 必须被拒绝");

    let invalid_price = sqlx::query(
        "INSERT INTO price_strategies (id,tenant_id,kind,product_id,partner_id,partner_role,price,effective_from,active,created_at,updated_at,sku_id) VALUES (?1,?2,'purchase',?3,?4,'supplier','12.50',?5,1,?5,?5,?6)",
    )
    .bind(PriceStrategyId::new().to_string())
    .bind(fixture.tenant.to_string())
    .bind(fixture.product.to_string())
    .bind(fixture.partner.to_string())
    .bind(&now)
    .bind(sku.id.to_string())
    .execute(&fixture.pool)
    .await;
    assert!(invalid_price.is_err(), "跨租户价格策略 sku_id 必须被拒绝");
}
