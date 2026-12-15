#![cfg(feature = "postgres")]

mod support;

use std::sync::Arc;

use chrono::Utc;
use jxc_application::{
    ActorContext, CatalogService, DefaultDocumentNumberGenerator, DefaultPriceStrategy,
    DocumentNumberGenerator, InventoryService, MasterDataService, PriceStrategy,
    PriceStrategyWritePort, ProductBarcodeWritePort, ProductPartnerLinkWritePort, PurchaseService,
    SalesService, ScaleWritePort,
};
use jxc_application::{CategoryWritePort, MasterDataWritePort};
use jxc_contracts::*;
use jxc_domain::PriceStrategy as PriceStrategyEntity;
use jxc_domain::{
    BarcodeType, CatalogQuery, CatalogRepository, Category, CategoryKind, DeactivationTarget,
    DomainError, Goods, GoodsDeleteMode, GoodsFlags, GoodsId, GoodsRepository, GoodsSyncField,
    MasterDataAuditOperation, MasterDataAuditTargetType, NameOwnerKind, Page, Pagination,
    PartnerKind, PartnerRole, Price6, PriceStrategyKind, PriceStrategyRepository, Product,
    ProductBarcode, ProductId, ProductPartnerLink, ProductScaleCode, Qty4, Rate6, Role,
    ScaleDevice, ScaleRepository, ScaleRule, ScaleValueKind, Sku, TenantId, UnitId, UserId,
    WarehouseId,
};
use jxc_infrastructure::repositories::catalog::PgCatalogRepository;
use jxc_infrastructure::{
    PgCatalogWriter, PgGoodsRepository, PgInventoryWriter, PgMasterDataWriter,
    PgPriceStrategyRepository, PgPriceStrategyWriter, PgPurchaseOrderWriter, PgRepositories,
    PgSalesOrderWriter, PgScaleStore,
};
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

fn database_url() -> String {
    support::postgres_test_database_url("JXC_INFRA_TEST_DATABASE_URL")
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn migrations_tenant_isolation_constraints_and_append_only_ledger() {
    let url = database_url();
    let pool = PgPool::connect(&url).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    let migrator = sqlx::migrate!("../../migrations-v2/postgres");
    migrator.run(&pool).await.unwrap();
    migrator.run(&pool).await.unwrap();

    let tenant_a = TenantId::new();
    let tenant_b = TenantId::new();
    sqlx::query("INSERT INTO tenants (id, name) VALUES ($1, 'A'), ($2, 'B')")
        .bind(tenant_a.as_uuid())
        .bind(tenant_b.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    let repositories = PgRepositories::new(pool.clone());
    let products = repositories.product_repository();
    let product = Product::new(
        tenant_a,
        "SKU-ISO".into(),
        "租户隔离商品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    products.create(&product).await.unwrap();

    assert!(products.find(tenant_a, product.id).await.unwrap().is_some());
    assert!(products.find(tenant_b, product.id).await.unwrap().is_none());
    let page: Page<Product> = products
        .list(
            tenant_b,
            None,
            Pagination {
                limit: 20,
                offset: 0,
            },
        )
        .await
        .unwrap();
    assert!(page.items.is_empty());

    let duplicate = Product::new(
        tenant_a,
        "SKU-ISO".into(),
        "重复 SKU".into(),
        None,
        "件".into(),
    )
    .unwrap();
    assert!(products.create(&duplicate).await.is_err());

    let other_tenant_duplicate = Product::new(
        tenant_b,
        "SKU-ISO".into(),
        "另一租户同名 SKU".into(),
        None,
        "件".into(),
    )
    .unwrap();
    products.create(&other_tenant_duplicate).await.unwrap();

    let warehouse =
        jxc_domain::Warehouse::new(tenant_a, "WH-ISO".into(), "隔离仓库".into(), None).unwrap();
    repositories
        .warehouse_repository()
        .create(&warehouse)
        .await
        .unwrap();
    let partner = jxc_domain::Partner::new(
        tenant_a,
        PartnerKind::Supplier,
        "SUP-ISO".into(),
        "隔离供应商".into(),
        None,
        None,
    )
    .unwrap();
    repositories
        .partner_repository()
        .create(&partner)
        .await
        .unwrap();

    sqlx::query(
        r#"INSERT INTO stock_movements
           (id, tenant_id, warehouse_id, product_id, movement_type, quantity,
            input_quantity, balance_after, reference_type, reference_id)
           VALUES ($1,$2,$3,$4,'adjustment_in',1,1,1,'test',$5)"#,
    )
    .bind(jxc_domain::StockMovementId::new().as_uuid())
    .bind(tenant_a.as_uuid())
    .bind(warehouse.id.as_uuid())
    .bind(product.id.as_uuid())
    .bind(product.id.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let update = sqlx::query("UPDATE stock_movements SET note='mutated'")
        .execute(&pool)
        .await;
    assert!(update.is_err(), "库存台账必须禁止更新");
    let delete = sqlx::query("DELETE FROM stock_movements")
        .execute(&pool)
        .await;
    assert!(delete.is_err(), "库存台账必须禁止删除");

    let same_sku_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM products WHERE tenant_id=$1 AND sku='SKU-ISO'")
            .bind(tenant_a.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(same_sku_count, 1);
    assert_ne!(product.id, ProductId::new());
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn goods_and_sku_roundtrip_preserves_fixed_point_and_utc_micros() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();

    let tenant = TenantId::new();
    let other_tenant = TenantId::new();
    let unit_id = UnitId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG 商品'),($2,'PG 另一租户')")
        .bind(tenant.as_uuid())
        .bind(other_tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,code,name) VALUES ($1,$2,'PCS','枚')")
        .bind(unit_id.as_uuid())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    let repository = PgGoodsRepository::new(pool.clone());
    let mut goods = Goods::new(
        tenant,
        "G-PG-ROUNDTRIP",
        "PG 定点商品",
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
    goods.reference_purchase_price = Some(Price6::from_raw(1_234_567));
    goods.reference_sale_price = Some(Price6::from_raw(2_345_678));
    goods.minimum_stock = Some(Qty4::from_raw(1_000));
    goods.maximum_stock = Some(Qty4::from_raw(99_999_999));
    let created_at = chrono::DateTime::parse_from_rfc3339("2026-12-10T01:02:03.123456Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    goods.created_at = created_at;
    goods.updated_at = created_at;
    repository.create_goods(&goods).await.unwrap();

    let loaded = repository
        .find_goods(tenant, goods.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded.base_unit_name, "枚");
    assert_eq!(loaded.reference_purchase_price.unwrap().raw(), 1_234_567);
    assert_eq!(loaded.reference_sale_price.unwrap().raw(), 2_345_678);
    assert_eq!(loaded.minimum_stock.unwrap().raw(), 1_000);
    assert_eq!(loaded.maximum_stock.unwrap().raw(), 99_999_999);
    assert!(loaded.flags.has_batch && loaded.flags.has_expire);
    assert_eq!(
        loaded.created_at.timestamp_micros(),
        created_at.timestamp_micros()
    );
    assert!(
        repository
            .find_goods(other_tenant, goods.id)
            .await
            .unwrap()
            .is_none()
    );

    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-PG-ROUNDTRIP",
        "盒",
        Rate6::from_raw(30_000_000),
        Some("30 枚装".into()),
        Some("6900000000002".into()),
    )
    .unwrap();
    repository.create_sku(&sku).await.unwrap();
    let loaded_sku = repository
        .find_sku_by_code(tenant, "SKU-PG-ROUNDTRIP")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded_sku.conversion_rate.raw(), 30_000_000);
    assert_eq!(loaded_sku.unit_name, "");
    assert_eq!(loaded_sku.barcode.as_deref(), Some("6900000000002"));
    assert_eq!(
        loaded_sku.created_at.timestamp_micros(),
        sku.created_at.timestamp_micros()
    );
    assert!(
        repository
            .find_sku(other_tenant, sku.id)
            .await
            .unwrap()
            .is_none()
    );

    let duplicate = Goods::new(
        tenant,
        "g-pg-roundtrip",
        "重复编码",
        None,
        "枚",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    assert!(repository.create_goods(&duplicate).await.is_err());
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn goods_simple_create_idempotent_search_and_deactivation_match_sqlite() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();

    let tenant = TenantId::new();
    let unit_id = UnitId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG 停用检查')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,code,name) VALUES ($1,$2,'PCS','枚')")
        .bind(unit_id.as_uuid())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let repo = PgGoodsRepository::new(pool.clone());
    let mut goods = Goods::new(
        tenant,
        "G-PG-SIMPLE",
        "PG 简易物料",
        None,
        "枚",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    goods.base_unit_id = Some(unit_id);
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-PG-SIMPLE",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let saved = repo
        .create_goods_with_default_sku_idempotent(
            &goods,
            &sku,
            UserId::new(),
            "pg-simple-create-key-0001",
        )
        .await
        .unwrap();
    let saved_goods = saved.value.0;
    let saved_sku = saved.value.1;
    assert_eq!(saved_goods.id, goods.id);
    let replayed = repo
        .create_goods_with_default_sku_idempotent(
            &Goods {
                name: "不应覆盖".into(),
                ..goods.clone()
            },
            &sku,
            UserId::new(),
            "pg-simple-create-key-0001",
        )
        .await
        .unwrap();
    assert_eq!(replayed.value.0.name, "PG 简易物料");
    assert_eq!(replayed.value.1.id, saved_sku.id);

    let (items, total) = repo
        .search_goods(tenant, "simple", Some(true), 10, 0)
        .await
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(items[0].id, saved_goods.id);

    let warehouse = WarehouseId::new();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,'W-PG-BLOCK','PG 停用仓')",
    )
    .bind(warehouse.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_bills (id,tenant_id,bill_type,bill_no,bill_date,warehouse_id,status,created_at,updated_at) \
         VALUES ($1,$2,'other_out','PG-BILL-OPEN',NOW(),$3,'draft',NOW(),NOW())",
    )
    .bind(Uuid::now_v7())
    .bind(tenant.as_uuid())
    .bind(warehouse.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    let bill_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM stock_bills WHERE tenant_id=$1 AND bill_no='PG-BILL-OPEN'",
    )
    .bind(tenant.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO stock_bill_details (id,tenant_id,bill_id,line_no,sku_id,qty) VALUES ($1,$2,$3,1,$4,10000)")
        .bind(Uuid::now_v7())
        .bind(tenant.as_uuid())
        .bind(bill_id)
        .bind(sku.id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let impact = repo
        .deactivation_impact(tenant, DeactivationTarget::Goods(goods.id))
        .await
        .unwrap();
    assert!(impact.blocked());
    assert_eq!(impact.open_stock_bills, vec!["PG-BILL-OPEN"]);
    let mut loaded = repo.find_goods(tenant, goods.id).await.unwrap().unwrap();
    loaded.active = false;
    assert!(matches!(
        repo.update_goods(&loaded).await,
        Err(DomainError::Conflict(_))
    ));
    sqlx::query("UPDATE stock_bills SET status='void' WHERE tenant_id=$1 AND id=$2")
        .bind(tenant.as_uuid())
        .bind(bill_id)
        .execute(&pool)
        .await
        .unwrap();
    repo.update_goods_idempotent(&loaded, UserId::new(), "pg-goods-deactivate-key-0001")
        .await
        .unwrap();
    assert!(
        !repo
            .find_goods(tenant, goods.id)
            .await
            .unwrap()
            .unwrap()
            .active
    );
    assert!(repo.find_sku(tenant, sku.id).await.unwrap().unwrap().active);
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn master_data_audit_persists_jsonb_diffs_and_rejects_mutation() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();

    let tenant = TenantId::new();
    let actor = UserId::new();
    let unit_id = UnitId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG 审计')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES ($1,$2,'audit-admin','unused','PG 审计员','admin',TRUE)",
    )
    .bind(actor.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,code,name) VALUES ($1,$2,'PCS','枚')")
        .bind(unit_id.as_uuid())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    let repo = PgGoodsRepository::new(pool.clone());
    let mut goods = Goods::new(
        tenant,
        "G-PG-AUDIT",
        "PG 审计前",
        None,
        "枚",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    goods.base_unit_id = Some(unit_id);
    repo.create_goods(&goods).await.unwrap();
    let mut changed = repo.find_goods(tenant, goods.id).await.unwrap().unwrap();
    changed.name = "PG 审计后".into();
    changed.image_url = Some("data:image/png;base64,PG_SECRET_IMAGE".into());
    changed.updated_at = chrono::Utc::now();
    repo.update_goods_idempotent(&changed, actor, "pg-audit-update-0001")
        .await
        .unwrap();
    repo.update_goods_idempotent(&changed, actor, "pg-audit-update-0001")
        .await
        .unwrap();

    let (logs, total) = repo
        .list_master_data_audit_logs(
            tenant,
            Some(MasterDataAuditTargetType::Goods),
            Some(goods.id.as_uuid()),
            Some(actor),
            50,
            0,
        )
        .await
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(logs[0].operator_name.as_deref(), Some("PG 审计员"));
    assert_eq!(logs[0].operate_type, MasterDataAuditOperation::Update);
    assert!(logs[0].diff.iter().any(|change| {
        change.field == "name"
            && change.before == serde_json::json!("PG 审计前")
            && change.after == serde_json::json!("PG 审计后")
    }));
    assert!(logs[0].diff.iter().any(|change| {
        change.field == "image_url"
            && change
                .after
                .as_str()
                .is_some_and(|value| value.starts_with("[已设置；"))
    }));
    let stored: serde_json::Value =
        sqlx::query_scalar("SELECT diff_content FROM master_data_audit_log WHERE target_id=$1")
            .bind(goods.id.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!stored.to_string().contains("PG_SECRET_IMAGE"));
    assert!(
        repo.list_master_data_audit_logs(TenantId::new(), None, None, None, 50, 0,)
            .await
            .unwrap()
            .1
            == 0
    );

    let audit_id = logs[0].id;
    let update = sqlx::query("UPDATE master_data_audit_log SET operate_type='update' WHERE id=$1")
        .bind(audit_id)
        .execute(&pool)
        .await;
    assert!(update.is_err());
    let delete = sqlx::query("DELETE FROM master_data_audit_log WHERE id=$1")
        .bind(audit_id)
        .execute(&pool)
        .await;
    assert!(delete.is_err());
    let truncate = sqlx::query("TRUNCATE master_data_audit_log")
        .execute(&pool)
        .await;
    assert!(truncate.is_err(), "audit rows must not be truncated");

    let product = Product::new(
        tenant,
        "PG-LEGACY-SHARED".into(),
        "PG 旧共享资料".into(),
        Some("PG 旧规格".into()),
        "枚".into(),
    )
    .unwrap();
    PgMasterDataWriter::new(pool.clone())
        .create_product(&product, actor, "pg-legacy-shared-product-create")
        .await
        .unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "PG-LEGACY-SHARED-SKU",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    repo.create_sku(&sku).await.unwrap();
    repo.bind_product_sku(tenant, product.id, sku.id, Utc::now())
        .await
        .unwrap();
    let synced = Product {
        specification: Some("PG 旧页同步规格".into()),
        image_url: Some("data:image/png;base64,PG_LEGACY_SHARED".into()),
        ..product.clone()
    };
    PgMasterDataWriter::new(pool.clone())
        .update_product(
            &synced,
            Some(actor),
            true,
            None,
            "pg-legacy-goods-sync-0001",
        )
        .await
        .unwrap();
    let shared = repo.find_goods(tenant, goods.id).await.unwrap().unwrap();
    assert_eq!(shared.spec_base.as_deref(), Some("PG 旧页同步规格"));
    assert_eq!(
        shared.image_url.as_deref(),
        Some("data:image/png;base64,PG_LEGACY_SHARED")
    );
    let shared_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM master_data_audit_log \
         WHERE tenant_id=$1 AND target_type='goods' AND target_id=$2 \
           AND idempotency_key='pg-legacy-goods-sync-0001'",
    )
    .bind(tenant.as_uuid())
    .bind(goods.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(shared_audits, 1);

    let cleared = Product {
        specification: None,
        image_url: None,
        ..synced.clone()
    };
    PgMasterDataWriter::new(pool.clone())
        .update_product(
            &cleared,
            Some(actor),
            false,
            None,
            "pg-legacy-clear-local-only",
        )
        .await
        .unwrap();
    PgMasterDataWriter::new(pool.clone())
        .update_product(
            &cleared,
            Some(actor),
            true,
            Some(&[
                GoodsSyncField::Specification,
                GoodsSyncField::Category,
                GoodsSyncField::Image,
                GoodsSyncField::ReferencePurchasePrice,
                GoodsSyncField::ReferenceSalePrice,
            ]),
            "pg-legacy-clear-goods",
        )
        .await
        .unwrap();
    let cleared_goods = repo.find_goods(tenant, goods.id).await.unwrap().unwrap();
    assert_eq!(cleared_goods.spec_base, None);
    assert_eq!(cleared_goods.image_url, None);
    let clear_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM master_data_audit_log \
         WHERE tenant_id=$1 AND target_type='goods' AND target_id=$2 \
           AND idempotency_key='pg-legacy-clear-goods'",
    )
    .bind(tenant.as_uuid())
    .bind(goods.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(clear_audits, 1);
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn legacy_create_name_unit_active_sync_and_summary_roundtrip() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();

    let tenant = TenantId::new();
    let actor = UserId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG 旧商品反向同步')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES ($1,$2,'pg-legacy-sync-admin','unused','PG 同步管理员','admin',TRUE)",
    )
    .bind(actor.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    let unit_id = UnitId::new();
    sqlx::query("INSERT INTO units (id,tenant_id,code,name) VALUES ($1,$2,'PCS','枚')")
        .bind(unit_id.as_uuid())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    let product = Product::new(
        tenant,
        "PG-OLD-CREATE-SHARED".into(),
        "PG 创建名称".into(),
        Some("PG 基本规格".into()),
        "枚".into(),
    )
    .unwrap();
    let goods = Goods::new(
        tenant,
        product.sku.clone(),
        product.name.clone(),
        product.specification.clone(),
        product.unit.clone(),
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        product.sku.clone(),
        product.unit.clone(),
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let repo = PgGoodsRepository::new(pool.clone());
    let created = repo
        .create_legacy_product_with_default_sku(
            &product,
            &goods,
            &sku,
            actor,
            "pg-legacy-shared-create-0001",
        )
        .await
        .unwrap();
    assert_eq!(created.id, product.id);
    let replay = repo
        .create_legacy_product_with_default_sku(
            &Product {
                name: "不得覆盖".into(),
                ..product.clone()
            },
            &goods,
            &sku,
            actor,
            "pg-legacy-shared-create-0001",
        )
        .await
        .unwrap();
    assert_eq!(replay.name, "PG 创建名称");
    let binding = repo
        .find_binding_for_product(tenant, product.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(binding.sku_id, sku.id);
    let summary = repo
        .find_goods_specs_for_products(tenant, &[product.id])
        .await
        .unwrap();
    assert_eq!(summary.len(), 1);
    assert_eq!(summary[0].goods_id, goods.id);
    assert_eq!(summary[0].name, "PG 创建名称");
    assert_eq!(summary[0].base_unit_name, "枚");
    assert!(summary[0].active);

    let changed = Product {
        name: "PG 同步新名称".into(),
        unit: "箱".into(),
        ..product.clone()
    };
    PgMasterDataWriter::new(pool.clone())
        .update_product(
            &changed,
            Some(actor),
            true,
            Some(&[GoodsSyncField::Name, GoodsSyncField::Unit]),
            "pg-legacy-name-unit-sync-0001",
        )
        .await
        .unwrap();
    let shared = repo.find_goods(tenant, goods.id).await.unwrap().unwrap();
    assert_eq!(shared.name, "PG 同步新名称");
    assert_eq!(shared.base_unit_name, "箱");
    let catalog = PgCatalogRepository::new(pool.clone());
    for keyword in ["PG 同步新名称", "PG 基本规格"] {
        let page = catalog
            .search_products(
                tenant,
                &CatalogQuery {
                    keyword: Some(keyword.into()),
                    category_id: None,
                    include_descendants: false,
                    roles: None,
                },
                Pagination {
                    limit: 20,
                    offset: 0,
                },
            )
            .await
            .unwrap();
        assert_eq!(page.total, 1, "PG 应按共享资料 {keyword} 命中");
        assert_eq!(page.items[0].id, product.id);
    }
    let loaded_sku = repo.find_sku(tenant, sku.id).await.unwrap().unwrap();
    assert_eq!(loaded_sku.unit_name, "箱");
    assert_eq!(loaded_sku.conversion_rate.raw(), 1_000_000);
    let unit_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM units WHERE tenant_id=$1 AND name='箱'")
            .bind(tenant.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(unit_count, 1);

    let deactivated = Product {
        active: false,
        ..changed
    };
    PgMasterDataWriter::new(pool.clone())
        .update_product(
            &deactivated,
            Some(actor),
            true,
            Some(&[GoodsSyncField::Active]),
            "pg-legacy-active-sync-0001",
        )
        .await
        .unwrap();
    assert!(
        !repo
            .find_goods(tenant, goods.id)
            .await
            .unwrap()
            .unwrap()
            .active
    );
    let summary = repo
        .find_goods_specs_for_products(tenant, &[product.id])
        .await
        .unwrap();
    assert!(!summary[0].active);
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn product_category_search_uses_bound_goods_without_null_fallback() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();

    let tenant = TenantId::new();
    let actor = UserId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG 商品分类筛选')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES ($1,$2,'category-admin','unused','分类管理员','admin',TRUE)",
    )
    .bind(actor.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    let old_category = Category::new(
        tenant,
        CategoryKind::Product,
        None,
        "PG-OLD-CAT".into(),
        "PG 旧分类".into(),
        0,
    )
    .unwrap();
    let parent = Category::new(
        tenant,
        CategoryKind::Product,
        None,
        "PG-GOODS-PARENT".into(),
        "PG 物料父分类".into(),
        0,
    )
    .unwrap();
    let child = Category::new(
        tenant,
        CategoryKind::Product,
        Some(parent.id),
        "PG-GOODS-CHILD".into(),
        "PG 物料子分类".into(),
        0,
    )
    .unwrap();
    let writer = PgCatalogWriter::new(pool.clone());
    for category in [&old_category, &parent, &child] {
        CategoryWritePort::create(&writer, category, &format!("pg-cat-{}", category.id))
            .await
            .unwrap();
    }

    let master_writer = PgMasterDataWriter::new(pool.clone());
    let mut legacy = Vec::new();
    for code in ["PG-CAT-BOUND", "PG-CAT-UNBOUND", "PG-CAT-CLEARED"] {
        let product = Product::new_with_category(
            tenant,
            code.into(),
            code.into(),
            Some("旧规格".into()),
            "件".into(),
            Some(old_category.id),
        )
        .unwrap();
        master_writer
            .create_product(&product, actor, &format!("pg-cat-product-{code}"))
            .await
            .unwrap();
        legacy.push(product);
    }

    let goods_repo = PgGoodsRepository::new(pool.clone());
    for (index, product) in legacy.iter().enumerate() {
        if index == 1 {
            continue;
        }
        let mut goods = Goods::new(
            tenant,
            format!("G-{index}"),
            format!("物料 {index}"),
            None,
            "件",
            if index == 0 { Some(child.id) } else { None },
            GoodsFlags::default(),
        )
        .unwrap();
        let unit_id = UnitId::new();
        sqlx::query("INSERT INTO units (id,tenant_id,code,name) VALUES ($1,$2,$3,'件')")
            .bind(unit_id.as_uuid())
            .bind(tenant.as_uuid())
            .bind(format!("U-{index}"))
            .execute(&pool)
            .await
            .unwrap();
        goods.base_unit_id = Some(unit_id);
        goods_repo.create_goods(&goods).await.unwrap();
        let sku = Sku::new(
            tenant,
            goods.id,
            format!("SKU-{index}"),
            "件",
            Rate6::from_raw(1_000_000),
            None,
            None,
        )
        .unwrap();
        goods_repo.create_sku(&sku).await.unwrap();
        goods_repo
            .bind_product_sku(tenant, product.id, sku.id, Utc::now())
            .await
            .unwrap();
    }

    let catalog = PgCatalogRepository::new(pool.clone());
    let search = |category_id, include_descendants| {
        let catalog = &catalog;
        async move {
            catalog
                .search_products(
                    tenant,
                    &CatalogQuery {
                        keyword: None,
                        category_id: Some(category_id),
                        include_descendants,
                        roles: None,
                    },
                    Pagination {
                        limit: 20,
                        offset: 0,
                    },
                )
                .await
                .unwrap()
        }
    };
    let old_page = search(old_category.id, false).await;
    assert_eq!(old_page.total, 1);
    assert_eq!(old_page.items[0].id, legacy[1].id);
    let child_page = search(child.id, false).await;
    assert_eq!(child_page.total, 1);
    assert_eq!(child_page.items[0].id, legacy[0].id);
    let parent_page = search(parent.id, true).await;
    assert_eq!(parent_page.total, 1);
    assert_eq!(parent_page.items[0].id, legacy[0].id);

    let delete = CategoryWritePort::delete(
        &writer,
        tenant,
        CategoryKind::Product,
        child.id,
        "pg-cat-delete-goods-reference",
    )
    .await;
    assert!(delete.is_err(), "goods.category_id 也应阻止删除分类");
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn legacy_batch_and_scale_audits_share_idempotency_key_across_targets() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();

    let tenant = TenantId::new();
    let actor = UserId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG 统一旧主数据审计')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES ($1,$2,'audit-legacy-admin','unused','PG 旧资料审计','admin',TRUE)",
    )
    .bind(actor.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    let product = Product::new(
        tenant,
        "PG-AUDIT-LEGACY".into(),
        "PG 审计旧商品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    PgMasterDataWriter::new(pool.clone())
        .create_product(&product, actor, "pg-audit-product-create-0001")
        .await
        .unwrap();

    let mut first = ProductBarcode::new(
        tenant,
        product.id,
        BarcodeType::Supplier,
        "PG-PRIMARY-OLD".into(),
    )
    .unwrap();
    first
        .update(BarcodeType::Supplier, first.code_value.clone(), true, true)
        .unwrap();
    let catalog = PgCatalogWriter::new(pool.clone());
    catalog
        .create_barcode(&first, actor, "pg-audit-primary-create-0001")
        .await
        .unwrap();
    let mut imported = ProductBarcode::new(
        tenant,
        product.id,
        BarcodeType::Supplier,
        "PG-PRIMARY-IMPORT".into(),
    )
    .unwrap();
    imported
        .update(
            BarcodeType::Supplier,
            imported.code_value.clone(),
            true,
            true,
        )
        .unwrap();
    assert!(
        catalog
            .import_barcodes(
                tenant,
                std::slice::from_ref(&imported),
                actor,
                "pg-audit-primary-import-0001",
            )
            .await
            .unwrap()
    );
    assert!(
        !catalog
            .import_barcodes(
                tenant,
                std::slice::from_ref(&imported),
                actor,
                "pg-audit-primary-import-0001",
            )
            .await
            .unwrap()
    );
    let first_change: serde_json::Value = sqlx::query_scalar(
        "SELECT diff_content FROM master_data_audit_log \
         WHERE tenant_id=$1 AND target_type='product_barcode' AND target_id=$2 \
           AND idempotency_key='pg-audit-primary-import-0001' AND operate_type='update'",
    )
    .bind(tenant.as_uuid())
    .bind(first.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        first_change["changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|change| change["field"] == "is_primary")
    );
    let batch_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM master_data_audit_log \
         WHERE tenant_id=$1 AND idempotency_key='pg-audit-primary-import-0001'",
    )
    .bind(tenant.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(batch_rows, 2, "同键可记录多个目标，重放不新增");

    let device = ScaleDevice::new(
        tenant,
        None,
        "PG-AUDIT-SCALE".into(),
        "PG 审计秤".into(),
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
    let scale = PgScaleStore::new(pool.clone());
    scale
        .create_device(&device, "pg-audit-scale-device-0001")
        .await
        .unwrap();
    let code = ProductScaleCode::new(tenant, device.id, product.id, "00042".into()).unwrap();
    scale
        .create_product_scale_code(&code, actor, "pg-audit-plu-create-0001")
        .await
        .unwrap();
    scale
        .delete_product_scale_code(tenant, code.id, actor, "pg-audit-plu-delete-0001")
        .await
        .unwrap();
    let operations: Vec<String> = sqlx::query_scalar(
        "SELECT operate_type FROM master_data_audit_log \
         WHERE tenant_id=$1 AND target_type='product_scale_code' AND target_id=$2 \
         ORDER BY created_at,id",
    )
    .bind(tenant.as_uuid())
    .bind(code.id.as_uuid())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(operations, vec!["create", "delete"]);
    let deletion: serde_json::Value = sqlx::query_scalar(
        "SELECT diff_content FROM master_data_audit_log \
         WHERE tenant_id=$1 AND target_type='product_scale_code' AND target_id=$2 \
           AND operate_type='delete'",
    )
    .bind(tenant.as_uuid())
    .bind(code.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    let changes = deletion["changes"].as_array().unwrap();
    assert!(!changes.is_empty());
    assert!(changes.iter().all(|change| change["after"].is_null()));
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn goods_merge_and_scan_match_sqlite_transaction_semantics() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();
    let tenant = TenantId::new();
    let unit_id = UnitId::new();
    let actor = Uuid::now_v7();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG 合并扫码')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES ($1,$2,'admin','unused','管理员','admin',TRUE)",
    )
    .bind(actor)
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,code,name) VALUES ($1,$2,'PCS','枚')")
        .bind(unit_id.as_uuid())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let repo = PgGoodsRepository::new(pool.clone());
    let mut source = Goods::new(
        tenant,
        "G-PG-MERGE-SRC",
        "PG 源物料",
        None,
        "枚",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    source.base_unit_id = Some(unit_id);
    let mut target = Goods::new(
        tenant,
        "G-PG-MERGE-DST",
        "PG 目标物料",
        None,
        "枚",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    target.base_unit_id = Some(unit_id);
    repo.create_goods(&source).await.unwrap();
    repo.create_goods(&target).await.unwrap();
    let sku = Sku::new(
        tenant,
        source.id,
        "SKU-PG-MERGE",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        Some("PG-SCAN-CODE".into()),
    )
    .unwrap();
    repo.create_sku(&sku).await.unwrap();
    let lookup = repo.scan_sku(tenant, "PG-SCAN-CODE").await.unwrap();
    assert_eq!(lookup.matches[0].sku.id, sku.id);
    let preview = repo
        .goods_merge_impact(tenant, source.id, target.id)
        .await
        .unwrap();
    assert!(preview.allowed(), "{:?}", preview.blockers());
    let result = repo
        .merge_goods(
            tenant,
            source.id,
            target.id,
            jxc_domain::UserId::from(actor),
            "pg-goods-merge-key-0001",
        )
        .await
        .unwrap();
    assert_eq!(result.value.moved_sku_count, 1);
    assert!(result.value.source.merged_to_goods_id == Some(target.id));
    assert_eq!(
        repo.find_sku(tenant, sku.id)
            .await
            .unwrap()
            .unwrap()
            .goods_id,
        target.id
    );
    let audit: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE tenant_id=$1 AND action='goods.merged'",
    )
    .bind(tenant.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit, 1);
    let replay = repo
        .merge_goods(
            tenant,
            source.id,
            target.id,
            jxc_domain::UserId::from(actor),
            "pg-goods-merge-key-0001",
        )
        .await
        .unwrap();
    assert!(replay.replayed);
    assert!(replay.response_json.is_some());

    // 合并源仍通过 merged_to_goods_id 引用目标，物理删除目标必须被阻断。
    let delete_impact = repo.delete_impact(tenant, target.id).await.unwrap();
    assert_eq!(delete_impact.merged_source_goods_rows, 1);
    assert!(!delete_impact.allows_physical_delete());
    let delete_error = repo
        .delete_goods(
            tenant,
            target.id,
            jxc_domain::GoodsDeleteMode::Physical,
            jxc_domain::UserId::from(actor),
            "pg-delete-merged-target-0001",
        )
        .await
        .unwrap_err();
    assert!(delete_error.to_string().contains("合并到该物料"));
    assert!(repo.find_goods(tenant, target.id).await.unwrap().is_some());
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn goods_delete_replay_returns_snapshot_for_physical_and_business_modes() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();

    let tenant = TenantId::new();
    let unit_id = UnitId::new();
    let actor = Uuid::now_v7();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG 删除重放')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES ($1,$2,'actor-del-replay','unused','删除重放','admin',TRUE)",
    )
    .bind(actor)
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,code,name) VALUES ($1,$2,'PCS','枚')")
        .bind(unit_id.as_uuid())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    let repo = PgGoodsRepository::new(pool.clone());
    let actor = UserId::from(actor);
    for (code, mode, key) in [
        (
            "G-PG-DEL-PHYS",
            GoodsDeleteMode::Physical,
            "pg-del-phys-0001",
        ),
        ("G-PG-DEL-BIZ", GoodsDeleteMode::Business, "pg-del-biz-0001"),
    ] {
        let mut entity =
            Goods::new(tenant, code, code, None, "枚", None, GoodsFlags::default()).unwrap();
        entity.base_unit_id = Some(unit_id);
        repo.create_goods(&entity).await.unwrap();
        let sku = Sku::new(
            tenant,
            entity.id,
            format!("SKU-{code}"),
            "枚",
            Rate6::from_raw(1_000_000),
            None,
            None,
        )
        .unwrap();
        repo.create_sku(&sku).await.unwrap();

        let first = repo
            .delete_goods(tenant, entity.id, mode, actor, key)
            .await
            .unwrap();
        assert!(!first.replayed);
        let replay = repo
            .delete_goods(tenant, entity.id, mode, actor, key)
            .await
            .unwrap();
        assert!(replay.replayed, "{code} 同键重放必须标记 replayed");
        assert_eq!(replay.value.0.id, entity.id);
        assert_eq!(replay.value.1.len(), 1);
        assert_eq!(replay.value.1[0].id, sku.id);
    }
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn goods_physical_delete_is_blocked_by_immutable_rename_alias_fk() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();

    let tenant = TenantId::new();
    let unit_id = UnitId::new();
    let actor = Uuid::now_v7();
    let product_id = ProductId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG 删除改名别名')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES ($1,$2,'admin','unused','管理员','admin',TRUE)",
    )
    .bind(actor)
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,code,name) VALUES ($1,$2,'PCS','枚')")
        .bind(unit_id.as_uuid())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let repo = PgGoodsRepository::new(pool.clone());
    let mut goods = Goods::new(
        tenant,
        "G-PG-RENAME-DELETE",
        "PG 改名删除",
        None,
        "枚",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    goods.base_unit_id = Some(unit_id);
    repo.create_goods(&goods).await.unwrap();

    let product_unit_id = Uuid::now_v7();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO products (id,tenant_id,sku,name,unit,base_unit_id) \
         VALUES ($1,$2,'P-PG-RENAME-DELETE','历史商品','枚',$3)",
    )
    .bind(product_id.as_uuid())
    .bind(tenant.as_uuid())
    .bind(product_unit_id)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO product_units (id,tenant_id,product_id,name,factor_to_base,is_base,active) \
         VALUES ($1,$2,$3,'枚','1',TRUE,TRUE)",
    )
    .bind(product_unit_id)
    .bind(tenant.as_uuid())
    .bind(product_id.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO product_aliases \
         (id,tenant_id,owner_id,goods_id,alias_type,name,sort_order,source,active,historical_changed_at,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,'name','历史改名',1,'rename',TRUE,$5,$5,$5)",
    )
    .bind(Uuid::now_v7())
    .bind(tenant.as_uuid())
    .bind(product_id.as_uuid())
    .bind(goods.id.as_uuid())
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();

    let impact = repo.delete_impact(tenant, goods.id).await.unwrap();
    assert_eq!(impact.immutable_rename_alias_rows, 1);
    assert!(!impact.allows_physical_delete());
    let error = repo
        .delete_goods(
            tenant,
            goods.id,
            jxc_domain::GoodsDeleteMode::Physical,
            jxc_domain::UserId::from(actor),
            "pg-delete-rename-alias-0001",
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("改名别名"));
    assert!(repo.find_goods(tenant, goods.id).await.unwrap().is_some());
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn alias_and_barcode_links_backfill_and_enforce_tenant_fk() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();

    let tenant = TenantId::new();
    let other = TenantId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG 关联'),($2,'PG 其他')")
        .bind(tenant.as_uuid())
        .bind(other.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let product_entity = Product::new(
        tenant,
        "OLD-PG-LINK".into(),
        "旧商品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    PgMasterDataWriter::new(pool.clone())
        .create_product(&product_entity, UserId::new(), "pg-product-for-alias-links")
        .await
        .unwrap();
    let product = product_entity.id;

    let goods = Goods::new(
        tenant,
        "G-PG-LINK",
        "PG 关联物料",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-PG-LINK",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let goods_repo = PgGoodsRepository::new(pool.clone());
    goods_repo.create_goods(&goods).await.unwrap();
    goods_repo.create_sku(&sku).await.unwrap();

    let alias_id = Uuid::now_v7();
    let barcode_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO product_aliases \
         (id,tenant_id,owner_id,alias_type,name,sort_order,source,active) \
         VALUES ($1,$2,$3,'name','PG 旧别名',1,'manual',TRUE)",
    )
    .bind(alias_id)
    .bind(tenant.as_uuid())
    .bind(product.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO product_barcodes \
         (id,tenant_id,product_id,code_type,code_value,is_primary,active) \
         VALUES ($1,$2,$3,'supplier','PG-LINK-001',FALSE,TRUE)",
    )
    .bind(barcode_id)
    .bind(tenant.as_uuid())
    .bind(product.as_uuid())
    .execute(&pool)
    .await
    .unwrap();

    goods_repo
        .bind_product_sku(tenant, product, sku.id, chrono::Utc::now())
        .await
        .unwrap();
    let linked_goods: Option<Uuid> =
        sqlx::query_scalar("SELECT goods_id FROM product_aliases WHERE tenant_id=$1 AND id=$2")
            .bind(tenant.as_uuid())
            .bind(alias_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let linked_sku: Option<Uuid> =
        sqlx::query_scalar("SELECT sku_id FROM product_barcodes WHERE tenant_id=$1 AND id=$2")
            .bind(tenant.as_uuid())
            .bind(barcode_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(linked_goods, Some(goods.id.as_uuid()));
    assert_eq!(linked_sku, Some(sku.id.as_uuid()));

    let other_goods = Goods::new(
        other,
        "G-PG-OTHER",
        "其他租户物料",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name) VALUES ($1,$2,$3,$4)")
        .bind(other_goods.id.as_uuid())
        .bind(other.as_uuid())
        .bind(&other_goods.goods_code)
        .bind(&other_goods.name)
        .execute(&pool)
        .await
        .unwrap();
    let invalid = sqlx::query(
        "INSERT INTO product_aliases \
         (id,tenant_id,owner_id,alias_type,name,sort_order,source,active,goods_id) \
         VALUES ($1,$2,$3,'name','跨租户',2,'manual',TRUE,$4)",
    )
    .bind(Uuid::now_v7())
    .bind(tenant.as_uuid())
    .bind(product.as_uuid())
    .bind(other_goods.id.as_uuid())
    .execute(&pool)
    .await;
    assert!(invalid.is_err(), "PG 复合外键必须拒绝跨租户 goods_id");
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn legacy_product_bridge_and_alias_aggregation_match_sqlite_scope() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();

    let tenant = TenantId::new();
    let actor = UserId::new();
    let unit_id = UnitId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG 旧商品桥接')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES ($1,$2,'admin','unused','管理员','admin',TRUE)",
    )
    .bind(actor.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,code,name) VALUES ($1,$2,'PCS','枚')")
        .bind(unit_id.as_uuid())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let goods_entity = Goods::new(
        tenant,
        "G-PG-BRIDGE",
        "PG 桥接物料",
        Some("30枚/盒".into()),
        "枚",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let mut goods_entity = goods_entity;
    goods_entity.base_unit_id = Some(unit_id);
    let sku = Sku::new(
        tenant,
        goods_entity.id,
        "SKU-PG-BRIDGE",
        "枚",
        Rate6::from_raw(1_000_000),
        Some("30枚/盒".into()),
        None,
    )
    .unwrap();
    let mut sku = sku;
    sku.unit_id = Some(unit_id);
    let repo = PgGoodsRepository::new(pool.clone());
    repo.create_goods(&goods_entity).await.unwrap();
    repo.create_sku(&sku).await.unwrap();
    assert!(
        repo.find_binding_for_sku(tenant, sku.id)
            .await
            .unwrap()
            .is_none()
    );

    let first = repo
        .ensure_legacy_product_for_sku(tenant, sku.id, actor, "pg-bridge-create-key-0001")
        .await
        .unwrap();
    let replay = repo
        .ensure_legacy_product_for_sku(tenant, sku.id, actor, "pg-bridge-create-key-0002")
        .await
        .unwrap();
    assert_eq!(first.product_id, replay.product_id);
    let product_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM products WHERE tenant_id=$1 AND sku=$2")
            .bind(tenant.as_uuid())
            .bind(&sku.sku_code)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(product_count, 1);
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE tenant_id=$1 AND action='goods.legacy_product_ensured' AND object_id=$2",
    )
    .bind(tenant.as_uuid())
    .bind(sku.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit_count, 1);

    let alias_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO product_aliases \
         (id,tenant_id,owner_id,goods_id,alias_type,name,sort_order,source,active) \
         VALUES ($1,$2,$3,$4,'name','PG 桥接别名',1,'manual',TRUE)",
    )
    .bind(alias_id)
    .bind(tenant.as_uuid())
    .bind(first.product_id.as_uuid())
    .bind(goods_entity.id.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    let catalog = PgCatalogRepository::new(pool.clone());
    let page = catalog
        .aliases(
            tenant,
            NameOwnerKind::Product,
            first.product_id.as_uuid(),
            Some(goods_entity.id),
            Pagination {
                limit: 50,
                offset: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].id.as_uuid(), alias_id);
    let forged = catalog
        .aliases(
            tenant,
            NameOwnerKind::Product,
            first.product_id.as_uuid(),
            Some(GoodsId::new()),
            Pagination {
                limit: 50,
                offset: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(forged.total, 0);
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn partner_scale_price_links_backfill_and_enforce_tenant_fk() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();

    let tenant = TenantId::new();
    let other = TenantId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG 三类关联'),($2,'PG 其他')")
        .bind(tenant.as_uuid())
        .bind(other.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let product_entity = Product::new(
        tenant,
        "OLD-PG-THREE-LINK".into(),
        "旧商品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    PgMasterDataWriter::new(pool.clone())
        .create_product(&product_entity, UserId::new(), "pg-product-for-three-links")
        .await
        .unwrap();
    let product = product_entity.id;
    let partner_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO partners (id,tenant_id,kind,is_supplier,is_customer,code,name) \
         VALUES ($1,$2,'supplier',TRUE,FALSE,'SUP-PG-THREE','PG 供应商')",
    )
    .bind(partner_id)
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    let device_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO scale_devices \
         (id,tenant_id,code,name,barcode_prefix,plu_length,value_kind,value_digits,value_decimal_places,check_digit) \
         VALUES ($1,$2,'SCALE-PG-THREE','PG 关联秤','25',5,'weight',5,3,FALSE)",
    )
    .bind(device_id)
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();

    let goods = Goods::new(
        tenant,
        "G-PG-THREE-LINK",
        "PG 三类关联物料",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-PG-THREE-LINK",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let goods_repo = PgGoodsRepository::new(pool.clone());
    goods_repo.create_goods(&goods).await.unwrap();
    goods_repo.create_sku(&sku).await.unwrap();

    let link_id = Uuid::now_v7();
    let scale_code_id = Uuid::now_v7();
    let strategy_id = Uuid::now_v7();
    let now = chrono::Utc::now();
    sqlx::query(
        "INSERT INTO product_partner_links \
         (id,tenant_id,product_id,partner_id,partner_role,product_name,product_code,active) \
         VALUES ($1,$2,$3,$4,'supplier','PG 供应商商品','PG-THREE-001',TRUE)",
    )
    .bind(link_id)
    .bind(tenant.as_uuid())
    .bind(product.as_uuid())
    .bind(partner_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO product_scale_codes \
         (id,tenant_id,scale_device_id,product_id,plu,active) \
         VALUES ($1,$2,$3,$4,'40001',TRUE)",
    )
    .bind(scale_code_id)
    .bind(tenant.as_uuid())
    .bind(device_id)
    .bind(product.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO price_strategies \
         (id,tenant_id,kind,product_id,partner_id,partner_role,price,effective_from,active) \
         VALUES ($1,$2,'purchase',$3,$4,'supplier','12.50',$5,TRUE)",
    )
    .bind(strategy_id)
    .bind(tenant.as_uuid())
    .bind(product.as_uuid())
    .bind(partner_id)
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();

    goods_repo
        .bind_product_sku(tenant, product, sku.id, now)
        .await
        .unwrap();
    let linked_goods: Option<Uuid> = sqlx::query_scalar(
        "SELECT goods_id FROM product_partner_links WHERE tenant_id=$1 AND id=$2",
    )
    .bind(tenant.as_uuid())
    .bind(link_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let linked_plu_sku: Option<Uuid> =
        sqlx::query_scalar("SELECT sku_id FROM product_scale_codes WHERE tenant_id=$1 AND id=$2")
            .bind(tenant.as_uuid())
            .bind(scale_code_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let linked_price_sku: Option<Uuid> =
        sqlx::query_scalar("SELECT sku_id FROM price_strategies WHERE tenant_id=$1 AND id=$2")
            .bind(tenant.as_uuid())
            .bind(strategy_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(linked_goods, Some(goods.id.as_uuid()));
    assert_eq!(linked_plu_sku, Some(sku.id.as_uuid()));
    assert_eq!(linked_price_sku, Some(sku.id.as_uuid()));

    let second_device_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO scale_devices \
         (id,tenant_id,code,name,barcode_prefix,plu_length,value_kind,value_digits,value_decimal_places,check_digit) \
         VALUES ($1,$2,'SCALE-PG-THREE-2','PG 第二台关联秤','26',5,'weight',5,3,FALSE)",
    )
    .bind(second_device_id)
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    let new_link = ProductPartnerLink::new(
        tenant,
        product,
        Some(partner_id.into()),
        PartnerRole::Supplier,
        Some("PG 新供应商商品".into()),
        Some("PG-THREE-NEW".into()),
    )
    .unwrap();
    let saved_link = ProductPartnerLinkWritePort::create(
        &PgCatalogWriter::new(pool.clone()),
        &new_link,
        UserId::new(),
        "pg-partner-link-after-binding",
    )
    .await
    .unwrap();
    assert_eq!(saved_link.goods_id, Some(goods.id));
    let catalog = PgRepositories::new(pool.clone()).catalog_repository();
    let read_link = catalog
        .product_partner_link(tenant, new_link.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read_link.goods_id, Some(goods.id));

    let new_code =
        ProductScaleCode::new(tenant, second_device_id.into(), product, "40002".into()).unwrap();
    let scale = PgScaleStore::new(pool.clone());
    let saved_code = scale
        .create_product_scale_code(&new_code, UserId::new(), "pg-scale-code-after-binding")
        .await
        .unwrap();
    assert_eq!(saved_code.sku_id, Some(sku.id));
    let read_code = scale
        .product_scale_code(tenant, new_code.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read_code.sku_id, Some(sku.id));

    let new_strategy = PriceStrategyEntity::new(
        tenant,
        PriceStrategyKind::Purchase,
        product,
        Some(partner_id.into()),
        Some(PartnerRole::Supplier),
        Decimal::new(12500, 4),
        now,
        None,
        Some("PG 新价格".into()),
    )
    .unwrap();
    let saved_strategy = PgPriceStrategyWriter::new(pool.clone())
        .create_strategy(
            &new_strategy,
            UserId::new(),
            "pg-price-strategy-after-binding",
        )
        .await
        .unwrap();
    assert_eq!(saved_strategy.sku_id, Some(sku.id));
    let read_strategy = PgPriceStrategyRepository::new(pool.clone())
        .find(tenant, new_strategy.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read_strategy.sku_id, Some(sku.id));

    let other_goods = Goods::new(
        other,
        "G-PG-OTHER-THREE",
        "其他租户物料",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name) VALUES ($1,$2,$3,$4)")
        .bind(other_goods.id.as_uuid())
        .bind(other.as_uuid())
        .bind(&other_goods.goods_code)
        .bind(&other_goods.name)
        .execute(&pool)
        .await
        .unwrap();
    let other_sku = Sku::new(
        other,
        other_goods.id,
        "SKU-PG-OTHER-THREE",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    sqlx::query(
        "INSERT INTO skus (id,tenant_id,goods_id,sku_code,conversion_rate) \
         VALUES ($1,$2,$3,$4,1000000)",
    )
    .bind(other_sku.id.as_uuid())
    .bind(other.as_uuid())
    .bind(other_goods.id.as_uuid())
    .bind(&other_sku.sku_code)
    .execute(&pool)
    .await
    .unwrap();

    let invalid_link =
        sqlx::query("UPDATE product_partner_links SET goods_id=$3 WHERE tenant_id=$1 AND id=$2")
            .bind(tenant.as_uuid())
            .bind(link_id)
            .bind(other_goods.id.as_uuid())
            .execute(&pool)
            .await;
    assert!(
        invalid_link.is_err(),
        "PG 必须拒绝跨租户往来单位商品 goods_id"
    );
    let invalid_scale =
        sqlx::query("UPDATE product_scale_codes SET sku_id=$3 WHERE tenant_id=$1 AND id=$2")
            .bind(tenant.as_uuid())
            .bind(scale_code_id)
            .bind(other_sku.id.as_uuid())
            .execute(&pool)
            .await;
    assert!(invalid_scale.is_err(), "PG 必须拒绝跨租户 PLU sku_id");
    let invalid_price =
        sqlx::query("UPDATE price_strategies SET sku_id=$3 WHERE tenant_id=$1 AND id=$2")
            .bind(tenant.as_uuid())
            .bind(strategy_id)
            .bind(other_sku.id.as_uuid())
            .execute(&pool)
            .await;
    assert!(invalid_price.is_err(), "PG 必须拒绝跨租户价格策略 sku_id");
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn default_product_sku_is_idempotent_and_backfills_goods_image() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();
    let tenant = TenantId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG 默认关联')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let product = Product::new(
        tenant,
        "OLD-PG-DEFAULT".into(),
        "PG 默认关联商品".into(),
        Some("规格".into()),
        "件".into(),
    )
    .unwrap();
    PgMasterDataWriter::new(pool.clone())
        .create_product(&product, UserId::new(), "pg-product-for-default-sku")
        .await
        .unwrap();
    sqlx::query(
        "UPDATE products SET image_url='data:image/png;base64,PG-OLD' WHERE tenant_id=$1 AND id=$2",
    )
    .bind(tenant.as_uuid())
    .bind(product.id.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    let repo = PgGoodsRepository::new(pool.clone());
    let first = repo
        .ensure_default_product_sku(tenant, product.id, chrono::Utc::now())
        .await
        .unwrap();
    let second = repo
        .ensure_default_product_sku(tenant, product.id, chrono::Utc::now())
        .await
        .unwrap();
    assert_eq!(first.sku_id, second.sku_id);
    let sku = repo.find_sku(tenant, first.sku_id).await.unwrap().unwrap();
    let goods = repo
        .find_goods(tenant, sku.goods_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        goods.image_url.as_deref(),
        Some("data:image/png;base64,PG-OLD")
    );
    assert_eq!(goods.base_unit_name, "件");
    assert_eq!(goods.spec_base.as_deref(), Some("规格"));
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM goods WHERE tenant_id=$1), (SELECT COUNT(*) FROM skus WHERE tenant_id=$1), (SELECT COUNT(*) FROM product_sku_bindings WHERE tenant_id=$1)",
    )
    .bind(tenant.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(counts, (1, 1, 1));
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn postgres_ordered_alias_migration_preserves_history_and_drops_legacy_tables() {
    let url = database_url();
    let pool = PgPool::connect(&url).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    let migrator = sqlx::migrate!("../../migrations-v2/postgres");
    migrator.run_to(10, &pool).await.unwrap();

    let tenant_id = TenantId::new();
    let user_id = jxc_domain::UserId::new();
    sqlx::query("INSERT INTO tenants (id, name) VALUES ($1, '有序别名迁移租户')")
        .bind(tenant_id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id, tenant_id, username, password_hash, display_name, role, active) VALUES ($1,$2,'admin','unused','管理员','admin',TRUE)",
    )
    .bind(user_id.as_uuid())
    .bind(tenant_id.as_uuid())
    .execute(&pool)
    .await
    .unwrap();

    let product_id = uuid::Uuid::new_v4();
    let partner_id = uuid::Uuid::new_v4();
    let warehouse_id = uuid::Uuid::new_v4();
    let manual_id = uuid::Uuid::new_v4();
    let history_ids = [
        uuid::Uuid::new_v4(),
        uuid::Uuid::new_v4(),
        uuid::Uuid::new_v4(),
    ];
    let mut setup = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO product_units (id, tenant_id, product_id, name, factor_to_base, is_base) VALUES ($1,$2,$1,'个',1,TRUE)",
    )
    .bind(product_id)
    .bind(tenant_id.as_uuid())
    .execute(&mut *setup)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO products (id, tenant_id, sku, name, unit, base_unit_id) VALUES ($1,$2,'MIG-SKU','当前商品','个',$1)",
    )
    .bind(product_id)
    .bind(tenant_id.as_uuid())
    .execute(&mut *setup)
    .await
    .unwrap();
    setup.commit().await.unwrap();
    sqlx::query(
        "INSERT INTO partners (id, tenant_id, kind, code, name, is_supplier) VALUES ($1,$2,'supplier','MIG-P','当前供应商',TRUE)",
    )
    .bind(partner_id)
    .bind(tenant_id.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id, tenant_id, code, name) VALUES ($1,$2,'MIG-W','当前仓库')",
    )
    .bind(warehouse_id)
    .bind(tenant_id.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO product_aliases (id, tenant_id, owner_id, name, created_at, updated_at) VALUES ($1,$2,$3,'手工别名','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z')",
    )
    .bind(manual_id)
    .bind(tenant_id.as_uuid())
    .bind(product_id)
    .execute(&pool)
    .await
    .unwrap();
    for (index, id) in history_ids.iter().enumerate() {
        let old_name = if index == 1 {
            "中间名称"
        } else {
            "旧商品"
        };
        let changed_at =
            chrono::DateTime::parse_from_rfc3339(&format!("2026-01-0{}T00:00:00Z", index + 2))
                .unwrap()
                .with_timezone(&chrono::Utc);
        sqlx::query(
            "INSERT INTO product_name_history (id, tenant_id, owner_id, old_name, changed_at, changed_by, reason) VALUES ($1,$2,$3,$4,$5,$6,'迁移原因')",
        )
        .bind(id)
        .bind(tenant_id.as_uuid())
        .bind(product_id)
        .bind(old_name)
        .bind(changed_at)
        .bind(user_id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    }
    let partner_history_id = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO partner_name_history (id, tenant_id, owner_id, old_name, changed_at) VALUES ($1,$2,$3,'旧供应商','2026-01-02T00:00:00Z')",
    )
    .bind(partner_history_id)
    .bind(tenant_id.as_uuid())
    .bind(partner_id)
    .execute(&pool)
    .await
    .unwrap();
    let warehouse_history_id = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO warehouse_name_history (id, tenant_id, owner_id, old_name, changed_at) VALUES ($1,$2,$3,'旧仓库','2026-01-02T00:00:00Z')",
    )
    .bind(warehouse_history_id)
    .bind(tenant_id.as_uuid())
    .bind(warehouse_id)
    .execute(&pool)
    .await
    .unwrap();

    migrator.run(&pool).await.unwrap();
    migrator.run(&pool).await.unwrap();

    type MigratedAlias = (
        Uuid,
        String,
        i32,
        String,
        Option<Uuid>,
        Option<String>,
        bool,
    );
    let rows: Vec<MigratedAlias> = sqlx::query_as(
        "SELECT id, name, sort_order, source, changed_by, reason, historical_changed_at IS NOT NULL FROM product_aliases ORDER BY sort_order",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows[0],
        (
            manual_id,
            "手工别名".into(),
            1,
            "manual".into(),
            None,
            None,
            false
        )
    );
    assert_eq!(rows[1].0, history_ids[0]);
    assert_eq!(rows[1].1, "旧商品");
    assert_eq!(rows[1].2, 2);
    assert_eq!(rows[1].3, "rename");
    assert_eq!(rows[1].4, Some(user_id.as_uuid()));
    assert_eq!(rows[1].5.as_deref(), Some("迁移原因"));
    assert!(rows[1].6);
    assert_eq!(rows[3].1, "旧商品");
    assert_eq!(rows[3].2, 4);

    let legacy_tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name IN ('product_name_history','partner_name_history','warehouse_name_history')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(legacy_tables, 0);
    let partner_alias: (Uuid, String, i32) =
        sqlx::query_as("SELECT id, name, sort_order FROM partner_aliases")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(partner_alias, (partner_history_id, "旧供应商".into(), 1));
    let warehouse_alias: (Uuid, String, i32) =
        sqlx::query_as("SELECT id, name, sort_order FROM warehouse_aliases")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(warehouse_alias, (warehouse_history_id, "旧仓库".into(), 1));
    assert!(
        sqlx::query("UPDATE product_aliases SET name='篡改' WHERE id=$1")
            .bind(history_ids[0])
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM product_aliases WHERE id=$1")
            .bind(history_ids[0])
            .execute(&pool)
            .await
            .is_err()
    );
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn postgres_idempotency_replay_matrix_preserves_entities_and_side_effects() {
    let url = database_url();
    let pool = PgPool::connect(&url).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("../../migrations-v2/postgres")
        .run(&pool)
        .await
        .unwrap();

    let tenant_id = TenantId::new();
    let user_id = jxc_domain::UserId::new();
    sqlx::query("INSERT INTO tenants (id, name) VALUES ($1, '幂等验收租户')")
        .bind(tenant_id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id, tenant_id, username, password_hash, display_name, role, active) VALUES ($1,$2,'admin','unused','管理员','admin',true)",
    )
    .bind(user_id.as_uuid())
    .bind(tenant_id.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    let actor = ActorContext {
        user_id,
        tenant_id,
        role: Role::Admin,
    };
    let repositories = PgRepositories::new(pool.clone());
    let products = repositories.product_repository();
    let warehouses = repositories.warehouse_repository();
    let partners = repositories.partner_repository();
    let catalog_repository = repositories.catalog_repository();
    let master_data = MasterDataService::new(
        products.clone(),
        warehouses.clone(),
        partners.clone(),
        catalog_repository.clone(),
        Arc::new(PgMasterDataWriter::new(pool.clone())),
    );
    let catalog = CatalogService::new(
        catalog_repository.clone(),
        Arc::new(PgCatalogWriter::new(pool.clone())),
        products.clone(),
        partners.clone(),
        warehouses.clone(),
    );
    let numbers: Arc<dyn DocumentNumberGenerator> = Arc::new(DefaultDocumentNumberGenerator);
    let pricing: Arc<dyn PriceStrategy> = Arc::new(DefaultPriceStrategy);
    let purchase = PurchaseService::new(
        repositories.purchase_order_repository(),
        partners.clone(),
        warehouses.clone(),
        products.clone(),
        Arc::new(PgPurchaseOrderWriter::new(pool.clone())),
        numbers.clone(),
        pricing.clone(),
        catalog_repository.clone(),
    );
    let sales = SalesService::new(
        repositories.sales_order_repository(),
        partners.clone(),
        warehouses.clone(),
        products.clone(),
        Arc::new(PgSalesOrderWriter::new(pool.clone())),
        numbers,
        pricing,
        catalog_repository.clone(),
    );
    let inventory = InventoryService::new(
        repositories.stock_repository(),
        Arc::new(PgInventoryWriter::new(pool.clone())),
        Arc::new(jxc_infrastructure::PgWarehouseScopeRepository::new(
            pool.clone(),
        )),
    );

    let category_request = CreateCategoryRequest {
        kind: "product".into(),
        parent_id: None,
        code: "REPLAY".into(),
        name: "幂等分类".into(),
        sort_order: 0,
    };
    let (category, category_replay) = tokio::join!(
        catalog.create_category(actor, category_request.clone(), "category-create-replay"),
        catalog.create_category(actor, category_request, "category-create-replay")
    );
    let category = category.unwrap();
    let category_replay = category_replay.unwrap();
    assert_eq!(category.id, category_replay.id);

    let product_request = CreateProductRequest {
        sku: "REPLAY-SKU".into(),
        name: "幂等商品".into(),
        specification: None,
        unit: "件".into(),

        category_id: Some(category.id),
        attributes: Default::default(),
        image_url: None,
        create_shared_goods: false,
    };
    let (product, product_replay) = tokio::join!(
        master_data.create_product(actor, product_request.clone(), "product-create-replay"),
        master_data.create_product(actor, product_request, "product-create-replay")
    );
    let product = product.unwrap();
    let product_replay = product_replay.unwrap();
    assert_eq!(product.id, product_replay.id);

    let partner = master_data
        .create_partner(
            actor,
            CreatePartnerRequest {
                kind: "supplier".into(),
                roles: Some(vec!["supplier".into(), "customer".into()]),
                category_id: None,
                code: "REPLAY-P".into(),
                name: "幂等往来单位".into(),
                contact_name: None,
                phone: None,
                attributes: Default::default(),
            },
            "partner-create-replay",
        )
        .await
        .unwrap();
    let warehouse = master_data
        .create_warehouse(
            actor,
            CreateWarehouseRequest {
                code: "REPLAY-W".into(),
                name: "幂等仓库".into(),
                address: None,
                category_id: None,
                attributes: Default::default(),
            },
            "warehouse-create-replay",
        )
        .await
        .unwrap();

    // Legacy orders post through the v2 batch ledger; bind the product to a
    // v2 SKU first, mirroring the SQLite catalog acceptance.
    let goods_repo = PgGoodsRepository::new(pool.clone());
    let goods = Goods::new(
        tenant_id,
        "G-REPLAY",
        "幂等商品",
        None,
        "件",
        None,
        GoodsFlags {
            track_inventory: true,
            ..GoodsFlags::default()
        },
    )
    .unwrap();
    goods_repo.create_goods(&goods).await.unwrap();
    let bound_sku = Sku::new(
        tenant_id,
        goods.id,
        "SKU-REPLAY-BASE",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    goods_repo.create_sku(&bound_sku).await.unwrap();
    goods_repo
        .bind_product_sku(
            tenant_id,
            ProductId::from_uuid(product.id),
            bound_sku.id,
            chrono::Utc::now(),
        )
        .await
        .unwrap();

    let purchase_request = CreatePurchaseOrderRequest {
        supplier_id: partner.id,
        warehouse_id: warehouse.id,
        lines: vec![OrderLineRequest {
            product_id: product.id,
            quantity: Decimal::from(2),
            unit_price: Decimal::from(10),
            unit_id: None,
        }],
    };
    let purchase_order = purchase
        .create(actor, purchase_request.clone(), "purchase-create-replay")
        .await
        .unwrap();
    let purchase_replay = purchase
        .create(actor, purchase_request, "purchase-create-replay")
        .await
        .unwrap();
    assert_eq!(purchase_order.id, purchase_replay.id);
    let submitted = purchase
        .submit(actor, purchase_order.id.into(), "purchase-submit-replay")
        .await
        .unwrap();
    let submitted_replay = purchase
        .submit(actor, purchase_order.id.into(), "purchase-submit-replay")
        .await
        .unwrap();
    assert_eq!(submitted.status, submitted_replay.status);
    let receipt_request = ReceivePurchaseRequest {
        lines: vec![ReceiptLineRequest {
            line_id: purchase_order.lines[0].id,
            quantity: Decimal::from(1),
        }],
    };
    let received = purchase
        .receive(
            actor,
            purchase_order.id.into(),
            receipt_request.clone(),
            "purchase-receive-replay",
        )
        .await
        .unwrap();
    let received_replay = purchase
        .receive(
            actor,
            purchase_order.id.into(),
            receipt_request,
            "purchase-receive-replay",
        )
        .await
        .unwrap();
    assert_eq!(received.lines[0].received_quantity, Decimal::from(1));
    assert_eq!(received_replay.lines[0].received_quantity, Decimal::from(1));
    let close_request = ClosePurchaseShortRequest {
        reason: "PG 短交差异不再补发".into(),
    };
    let closed = purchase
        .close_short(
            actor,
            purchase_order.id.into(),
            close_request.clone(),
            "purchase-short-close-replay",
        )
        .await
        .unwrap();
    let closed_replay = purchase
        .close_short(
            actor,
            purchase_order.id.into(),
            close_request,
            "purchase-short-close-replay",
        )
        .await
        .unwrap();
    assert_eq!(closed.status, "closed_short");
    assert_eq!(closed.lines[0].remaining_quantity, Decimal::from(1));
    assert_eq!(closed.close_reason.as_deref(), Some("PG 短交差异不再补发"));
    assert_eq!(
        closed_replay.closed_at.map(|at| at.timestamp_micros()),
        closed.closed_at.map(|at| at.timestamp_micros())
    );
    let short_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs \
         WHERE tenant_id=$1 AND action='purchase_order.short_close' AND object_id=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(purchase_order.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(short_audits, 1);

    let sales_request = CreateSalesOrderRequest {
        customer_id: partner.id,
        warehouse_id: warehouse.id,
        lines: vec![OrderLineRequest {
            product_id: product.id,
            quantity: Decimal::from(1),
            unit_price: Decimal::from(10),
            unit_id: None,
        }],
    };
    let sales_order = sales
        .create(actor, sales_request.clone(), "sales-create-replay")
        .await
        .unwrap();
    let sales_replay = sales
        .create(actor, sales_request, "sales-create-replay")
        .await
        .unwrap();
    assert_eq!(sales_order.id, sales_replay.id);
    let submitted = sales
        .submit(actor, sales_order.id.into(), "sales-submit-replay")
        .await
        .unwrap();
    let submitted_replay = sales
        .submit(actor, sales_order.id.into(), "sales-submit-replay")
        .await
        .unwrap();
    assert_eq!(submitted.status, submitted_replay.status);
    let shipment_request = ShipSalesRequest {
        lines: vec![ShipmentLineRequest {
            line_id: sales_order.lines[0].id,
            quantity: Decimal::from(1),
        }],
    };
    let shipped = sales
        .ship(
            actor,
            sales_order.id.into(),
            shipment_request.clone(),
            "sales-ship-replay",
        )
        .await
        .unwrap();
    let shipped_replay = sales
        .ship(
            actor,
            sales_order.id.into(),
            shipment_request,
            "sales-ship-replay",
        )
        .await
        .unwrap();
    assert_eq!(shipped.lines[0].shipped_quantity, Decimal::from(1));
    assert_eq!(shipped_replay.lines[0].shipped_quantity, Decimal::from(1));

    // The v2 ledger carries the legacy receipt/shipment with bill traceability.
    let flow_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_flows \
         WHERE tenant_id=$1 AND sku_id=$2 AND bill_id IS NOT NULL",
    )
    .bind(tenant_id.as_uuid())
    .bind(bound_sku.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(flow_count, 2);
    let bill_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_bills \
         WHERE tenant_id=$1 AND legacy_order_id IN ($2,$3)",
    )
    .bind(tenant_id.as_uuid())
    .bind(purchase_order.id)
    .bind(sales_order.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bill_count, 2);

    let adjustment_request = AdjustStockRequest {
        warehouse_id: warehouse.id,
        product_id: product.id,
        quantity: Decimal::from(3),
        unit_id: None,
        note: Some("幂等调整".into()),
    };
    let adjusted = inventory
        .adjust(actor, adjustment_request.clone(), "stock-adjust-replay")
        .await
        .unwrap();
    let adjusted_replay = inventory
        .adjust(actor, adjustment_request, "stock-adjust-replay")
        .await
        .unwrap();
    assert_eq!(adjusted.quantity, adjusted_replay.quantity);

    let cancel_purchase = purchase
        .create(
            actor,
            CreatePurchaseOrderRequest {
                supplier_id: partner.id,
                warehouse_id: warehouse.id,
                lines: vec![OrderLineRequest {
                    product_id: product.id,
                    quantity: Decimal::from(1),
                    unit_price: Decimal::from(10),
                    unit_id: None,
                }],
            },
            "purchase-create-cancel-replay",
        )
        .await
        .unwrap();
    let cancelled = purchase
        .cancel(actor, cancel_purchase.id.into(), "purchase-cancel-replay")
        .await
        .unwrap();
    let cancelled_replay = purchase
        .cancel(actor, cancel_purchase.id.into(), "purchase-cancel-replay")
        .await
        .unwrap();
    assert_eq!(cancelled.status, cancelled_replay.status);

    let cancel_sales = sales
        .create(
            actor,
            CreateSalesOrderRequest {
                customer_id: partner.id,
                warehouse_id: warehouse.id,
                lines: vec![OrderLineRequest {
                    product_id: product.id,
                    quantity: Decimal::from(1),
                    unit_price: Decimal::from(10),
                    unit_id: None,
                }],
            },
            "sales-create-cancel-replay",
        )
        .await
        .unwrap();
    let cancelled = sales
        .cancel(actor, cancel_sales.id.into(), "sales-cancel-replay")
        .await
        .unwrap();
    let cancelled_replay = sales
        .cancel(actor, cancel_sales.id.into(), "sales-cancel-replay")
        .await
        .unwrap();
    assert_eq!(cancelled.status, cancelled_replay.status);

    let movement_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM stock_movements WHERE tenant_id=$1")
            .bind(tenant_id.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    // Only the manual adjustment still writes the legacy stock_movements;
    // the receipt/shipment live in the v2 ledger asserted above.
    assert_eq!(movement_count, 1);
    let purchase_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM purchase_orders WHERE tenant_id=$1")
            .bind(tenant_id.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(purchase_count, 2);
    let sales_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sales_orders WHERE tenant_id=$1")
            .bind(tenant_id.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(sales_count, 2);
    pool.close().await;
}
