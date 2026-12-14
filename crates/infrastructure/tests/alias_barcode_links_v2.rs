#![cfg(feature = "sqlite")]

use jxc_application::{MasterDataWritePort, Migrator, NamingWritePort, ProductBarcodeWritePort};
use jxc_domain::*;
use jxc_infrastructure::{
    SqliteCatalogRepository, SqliteCatalogWriter, SqliteGoodsRepository, SqliteMasterDataWriter,
    SqliteMigrator,
};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn fixture() -> (sqlx::SqlitePool, TenantId, ProductId) {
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
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'关联测试')")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let product =
        Product::new(tenant, "OLD-001".into(), "旧商品".into(), None, "件".into()).unwrap();
    SqliteMasterDataWriter::new(pool.clone())
        .create_product(&product, UserId::new(), "legacy-product-for-links")
        .await
        .unwrap();
    (pool, tenant, product.id)
}

#[tokio::test]
async fn binding_backfills_existing_and_new_alias_barcode_links() {
    let (pool, tenant, product) = fixture().await;
    let writer = SqliteCatalogWriter::new(pool.clone());
    let catalog = SqliteCatalogRepository::new(pool.clone());

    let old_alias = Alias::new(
        tenant,
        NameOwnerKind::Product,
        product.as_uuid(),
        "历史别名".into(),
    )
    .unwrap();
    writer
        .create_alias(&old_alias, UserId::new(), "alias-before-bind")
        .await
        .unwrap();
    let old_barcode =
        ProductBarcode::new(tenant, product, BarcodeType::Ean13, "6901234567892".into()).unwrap();
    writer
        .create_barcode(&old_barcode, UserId::new(), "barcode-before-bind")
        .await
        .unwrap();

    let before_alias = catalog.alias(tenant, old_alias.id).await.unwrap().unwrap();
    let before_barcode = catalog
        .barcode(tenant, old_barcode.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(before_alias.goods_id, None);
    assert_eq!(before_barcode.sku_id, None);

    let goods_repo = SqliteGoodsRepository::new(pool.clone());
    let goods = Goods::new(
        tenant,
        "G-LINK",
        "关联物料",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    goods_repo.create_goods(&goods).await.unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-LINK",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    goods_repo.create_sku(&sku).await.unwrap();
    goods_repo
        .bind_product_sku(tenant, product, sku.id, chrono::Utc::now())
        .await
        .unwrap();

    let linked_alias = catalog.alias(tenant, old_alias.id).await.unwrap().unwrap();
    let linked_barcode = catalog
        .barcode(tenant, old_barcode.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(linked_alias.goods_id, Some(goods.id));
    assert_eq!(linked_barcode.sku_id, Some(sku.id));

    let new_alias = Alias::new(
        tenant,
        NameOwnerKind::Product,
        product.as_uuid(),
        "新别名".into(),
    )
    .unwrap();
    writer
        .create_alias(&new_alias, UserId::new(), "alias-after-bind")
        .await
        .unwrap();
    let new_barcode =
        ProductBarcode::new(tenant, product, BarcodeType::Ean8, "96385074".into()).unwrap();
    writer
        .create_barcode(&new_barcode, UserId::new(), "barcode-after-bind")
        .await
        .unwrap();
    let new_alias = catalog.alias(tenant, new_alias.id).await.unwrap().unwrap();
    let new_barcode = catalog
        .barcode(tenant, new_barcode.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(new_alias.goods_id, Some(goods.id));
    assert_eq!(new_barcode.sku_id, Some(sku.id));

    let resolved = catalog
        .active_barcode_by_code(tenant, "6901234567892")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(resolved.product_id, product);
    assert_eq!(resolved.sku_id, Some(sku.id));

    let partner = Partner::new(
        tenant,
        PartnerKind::Supplier,
        "SUP-LINK".into(),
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
    let partner_alias = Alias::new(
        tenant,
        NameOwnerKind::Partner,
        partner.id.as_uuid(),
        "供应商别名".into(),
    )
    .unwrap();
    writer
        .create_alias(&partner_alias, UserId::new(), "partner-alias-link")
        .await
        .unwrap();
    let partner_alias = catalog
        .alias(tenant, partner_alias.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(partner_alias.goods_id, None);
}

#[tokio::test]
async fn migration_0036_backfills_existing_bound_aliases_and_barcodes() {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    let migrator = sqlx::migrate!("../../migrations-v2/sqlite");
    migrator.run_to(35, &pool).await.unwrap();

    let tenant = TenantId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'迁移关联测试')")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let product = Product::new(
        tenant,
        "OLD-MIG".into(),
        "迁移商品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO products (id,tenant_id,sku,name,unit,base_unit_id) \
         VALUES (?1,?2,'OLD-MIG','迁移商品','件',?3)",
    )
    .bind(product.id.to_string())
    .bind(tenant.to_string())
    .bind(product.base_unit_id.to_string())
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO product_units (id,tenant_id,product_id,name,factor_to_base,is_base) \
         VALUES (?1,?2,?3,'件','1',1)",
    )
    .bind(product.base_unit_id.to_string())
    .bind(tenant.to_string())
    .bind(product.id.to_string())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let goods = Goods::new(
        tenant,
        "G-MIG",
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
        "SKU-MIG",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let goods_repo = SqliteGoodsRepository::new(pool.clone());
    goods_repo.create_goods(&goods).await.unwrap();
    goods_repo.create_sku(&sku).await.unwrap();

    let alias = Alias::renamed(
        tenant,
        NameOwnerKind::Product,
        product.id.as_uuid(),
        "历史改名".into(),
        None,
        chrono::Utc::now(),
    )
    .unwrap();
    let barcode = ProductBarcode::new(
        tenant,
        product.id,
        BarcodeType::Supplier,
        "MIGRATION-BEFORE".into(),
    )
    .unwrap();
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO product_aliases \
         (id,tenant_id,owner_id,alias_type,name,sort_order,source,active,historical_changed_at,created_at,updated_at) \
         VALUES (?1,?2,?3,'name','历史改名',1,'rename',1,?4,?4,?4)",
    )
    .bind(alias.id.to_string())
    .bind(tenant.to_string())
    .bind(product.id.to_string())
    .bind(&now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO product_barcodes \
         (id,tenant_id,product_id,code_type,code_value,is_primary,active,created_at,updated_at) \
         VALUES (?1,?2,?3,'supplier','MIGRATION-BEFORE',0,1,?4,?4)",
    )
    .bind(barcode.id.to_string())
    .bind(tenant.to_string())
    .bind(product.id.to_string())
    .bind(&now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO product_sku_bindings (tenant_id,product_id,sku_id,created_at) \
         VALUES (?1,?2,?3,?4)",
    )
    .bind(tenant.to_string())
    .bind(product.id.to_string())
    .bind(sku.id.to_string())
    .bind(&now)
    .execute(&pool)
    .await
    .unwrap();

    migrator.run(&pool).await.unwrap();
    let goods_id: Option<String> =
        sqlx::query_scalar("SELECT goods_id FROM product_aliases WHERE tenant_id=?1 AND id=?2")
            .bind(tenant.to_string())
            .bind(alias.id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    let sku_id: Option<String> =
        sqlx::query_scalar("SELECT sku_id FROM product_barcodes WHERE tenant_id=?1 AND id=?2")
            .bind(tenant.to_string())
            .bind(barcode.id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(goods_id.as_deref(), Some(goods.id.to_string().as_str()));
    assert_eq!(sku_id.as_deref(), Some(sku.id.to_string().as_str()));
}

#[tokio::test]
async fn database_rejects_cross_tenant_goods_and_sku_links() {
    let (pool, tenant, product) = fixture().await;
    let other = TenantId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'其他租户')")
        .bind(other.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let goods = Goods::new(
        other,
        "G-OTHER",
        "其他物料",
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
        .execute(&pool)
        .await
        .unwrap();

    let alias = Alias::new(
        tenant,
        NameOwnerKind::Product,
        product.as_uuid(),
        "跨租户别名".into(),
    )
    .unwrap();
    let result = sqlx::query(
        "INSERT INTO product_aliases \
         (id,tenant_id,owner_id,alias_type,name,sort_order,source,active,created_at,updated_at,goods_id) \
         VALUES (?1,?2,?3,'name','跨租户别名',1,'manual',1,?4,?4,?5)",
    )
    .bind(alias.id.to_string())
    .bind(tenant.to_string())
    .bind(product.to_string())
    .bind(chrono::Utc::now().to_rfc3339())
    .bind(goods.id.to_string())
    .execute(&pool)
    .await;
    assert!(result.is_err(), "跨租户 goods_id 必须被拒绝");

    let sku = Sku::new(
        other,
        goods.id,
        "SKU-OTHER",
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
        .execute(&pool)
        .await
        .unwrap();
    let barcode_id = ProductBarcodeId::new();
    let result = sqlx::query(
        "INSERT INTO product_barcodes \
         (id,tenant_id,product_id,code_type,code_value,is_primary,active,created_at,updated_at,sku_id) \
         VALUES (?1,?2,?3,'supplier','OTHER-SKU',0,1,?4,?4,?5)",
    )
    .bind(barcode_id.to_string())
    .bind(tenant.to_string())
    .bind(product.to_string())
    .bind(chrono::Utc::now().to_rfc3339())
    .bind(sku.id.to_string())
    .execute(&pool)
    .await;
    assert!(result.is_err(), "跨租户 sku_id 必须被拒绝");
}
