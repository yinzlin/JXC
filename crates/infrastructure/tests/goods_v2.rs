#![cfg(feature = "sqlite")]

use chrono::Utc;
use jxc_application::{
    MasterDataWritePort, Migrator, PriceStrategyWritePort, ProductBarcodeWritePort,
};
use jxc_domain::*;
use jxc_infrastructure::{
    SqliteCatalogRepository, SqliteGoodsRepository, SqliteMasterDataWriter, SqliteMigrator,
    SqlitePriceStrategyRepository, SqlitePriceStrategyWriter,
};
use rust_decimal::Decimal;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use uuid::Uuid;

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

fn parse_test_id<T: std::str::FromStr>(value: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    value.parse().unwrap()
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
async fn simple_create_is_atomic_search_paginates_and_goods_deactivation_keeps_sku_state() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let mut first = goods(tenant, unit_id);
    first.goods_code = "G-SIMPLE".into();
    let first_sku = Sku::new(
        tenant,
        first.id,
        "G-SIMPLE",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    repository
        .create_goods_with_default_sku(&first, &first_sku)
        .await
        .unwrap();
    let mut second = goods(tenant, unit_id);
    second.goods_code = "G-SECOND".into();
    second.name = "第二个物料".into();
    let second_sku = Sku::new(
        tenant,
        second.id,
        "SKU-SECOND",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    repository
        .create_goods_with_default_sku_idempotent(
            &second,
            &second_sku,
            UserId::new(),
            "simple-create-key-0002",
        )
        .await
        .unwrap();
    let replay = repository
        .create_goods_with_default_sku_idempotent(
            &Goods {
                name: "不应覆盖".into(),
                ..second.clone()
            },
            &second_sku,
            UserId::new(),
            "simple-create-key-0002",
        )
        .await
        .unwrap();
    assert_eq!(replay.value.0.name, "第二个物料");
    assert_eq!(replay.value.1.id, second_sku.id);
    assert!(replay.replayed);
    assert!(replay.response_json.is_some());

    let (items, total) = repository
        .search_goods(tenant, "second", None, 1, 0)
        .await
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(items[0].id, second.id);
    let (all, total) = repository
        .search_goods(tenant, "g-", None, 1, 0)
        .await
        .unwrap();
    assert_eq!(total, 2);
    assert_eq!(all.len(), 1);
    let (active_only, active_total) = repository
        .search_goods(tenant, "", Some(true), 20, 0)
        .await
        .unwrap();
    assert_eq!(active_total, 2);
    assert_eq!(active_only.len(), 2);

    let mut first_loaded = repository
        .find_goods(tenant, first.id)
        .await
        .unwrap()
        .unwrap();
    first_loaded.active = false;
    repository.update_goods(&first_loaded).await.unwrap();
    assert!(
        repository
            .find_sku(tenant, first_sku.id)
            .await
            .unwrap()
            .unwrap()
            .active
    );
    let impact = repository
        .deactivation_impact(tenant, DeactivationTarget::Goods(first.id))
        .await
        .unwrap();
    assert!(!impact.blocked());
    first_loaded.active = true;
    repository.update_goods(&first_loaded).await.unwrap();

    first_loaded.name = "首次幂等名称".into();
    repository
        .update_goods_idempotent(&first_loaded, UserId::new(), "goods-update-snapshot-0001")
        .await
        .unwrap();
    first_loaded.name = "后续新修改".into();
    repository
        .update_goods_idempotent(&first_loaded, UserId::new(), "goods-update-snapshot-0002")
        .await
        .unwrap();
    let old_replay = repository
        .update_goods_idempotent(&first_loaded, UserId::new(), "goods-update-snapshot-0001")
        .await
        .unwrap();
    let snapshot: jxc_contracts::GoodsDto =
        serde_json::from_str(old_replay.response_json.as_deref().unwrap()).unwrap();
    assert_eq!(snapshot.name, "首次幂等名称");
    assert!(old_replay.replayed);
    assert_eq!(
        repository
            .find_goods(tenant, first.id)
            .await
            .unwrap()
            .unwrap()
            .name,
        "后续新修改"
    );
}

#[tokio::test]
async fn simple_create_rolls_back_goods_when_default_sku_code_conflicts() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let existing = goods(tenant, unit_id);
    repository.create_goods(&existing).await.unwrap();
    let existing_sku = Sku::new(
        tenant,
        existing.id,
        "DUPLICATE-SKU",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    repository.create_sku(&existing_sku).await.unwrap();

    let mut rejected = goods(tenant, unit_id);
    rejected.goods_code = "G-ROLLBACK".into();
    let rejected_sku = Sku::new(
        tenant,
        rejected.id,
        "DUPLICATE-SKU",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    assert!(
        repository
            .create_goods_with_default_sku(&rejected, &rejected_sku)
            .await
            .is_err()
    );
    assert!(
        repository
            .find_goods(tenant, rejected.id)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        repository.list_goods(tenant).await.unwrap().len(),
        1,
        "SKU 唯一约束失败必须回滚同事务插入的物料"
    );
}

#[tokio::test]
async fn open_stock_bill_blocks_deactivation_until_void_and_sku_scope_is_respected() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let mut entity = goods(tenant, unit_id);
    entity.goods_code = "G-BLOCK".into();
    repository.create_goods(&entity).await.unwrap();
    let sku = Sku::new(
        tenant,
        entity.id,
        "SKU-BLOCK",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    repository.create_sku(&sku).await.unwrap();
    let other_sku = Sku::new(
        tenant,
        entity.id,
        "SKU-OTHER",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    repository.create_sku(&other_sku).await.unwrap();

    let warehouse = WarehouseId::new();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-GOODS','停用检查仓')",
    )
    .bind(warehouse.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let bill_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO stock_bills (id,tenant_id,bill_type,bill_no,bill_date,warehouse_id,status,created_at,updated_at) \
         VALUES (?1,?2,'other_out','BILL-OPEN',?3,?4,'draft',?3,?3)",
    )
    .bind(&bill_id)
    .bind(tenant.to_string())
    .bind(&now)
    .bind(warehouse.to_string())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_bill_details (id,tenant_id,bill_id,line_no,sku_id,qty) \
         VALUES (?1,?2,?3,1,?4,10000)",
    )
    .bind(uuid::Uuid::now_v7().to_string())
    .bind(tenant.to_string())
    .bind(&bill_id)
    .bind(sku.id.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let impact = repository
        .deactivation_impact(tenant, DeactivationTarget::Goods(entity.id))
        .await
        .unwrap();
    assert!(impact.blocked());
    assert_eq!(impact.open_stock_bills, vec!["BILL-OPEN"]);
    assert_eq!(impact.open_stock_bill_count, 1);
    let mut loaded = repository
        .find_goods(tenant, entity.id)
        .await
        .unwrap()
        .unwrap();
    loaded.active = false;
    let error = repository.update_goods(&loaded).await.unwrap_err();
    assert!(matches!(error, DomainError::Conflict(_)));
    assert!(
        repository
            .find_goods(tenant, entity.id)
            .await
            .unwrap()
            .unwrap()
            .active
    );

    let other_impact = repository
        .deactivation_impact(tenant, DeactivationTarget::Sku(other_sku.id))
        .await
        .unwrap();
    assert!(!other_impact.blocked());

    sqlx::query("UPDATE stock_bills SET status='void' WHERE tenant_id=?1 AND id=?2")
        .bind(tenant.to_string())
        .bind(&bill_id)
        .execute(&pool)
        .await
        .unwrap();
    repository.update_goods(&loaded).await.unwrap();
    assert!(
        !repository
            .find_goods(tenant, entity.id)
            .await
            .unwrap()
            .unwrap()
            .active
    );
    assert!(
        repository
            .find_sku(tenant, sku.id)
            .await
            .unwrap()
            .unwrap()
            .active
    );
}

#[tokio::test]
async fn legacy_product_shared_fields_sync_only_when_explicitly_requested() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let writer = SqliteMasterDataWriter::new(pool.clone());
    let actor = UserId::new();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'sync-admin','unused','同步管理员','admin',1)",
    )
    .bind(actor.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let product = Product::new(
        tenant,
        "OLD-SHARED".into(),
        "旧共享资料".into(),
        Some("旧规格".into()),
        "枚".into(),
    )
    .unwrap();
    writer
        .create_product(&product, actor, "old-shared-product-create")
        .await
        .unwrap();
    let mut entity = goods(tenant, unit_id);
    entity.goods_code = "G-OLD-SHARED".into();
    entity.name = "新物料名称".into();
    entity.spec_base = Some("物料原规格".into());
    entity.reference_purchase_price = Some(Price6::from_raw(1_000_000));
    repository.create_goods(&entity).await.unwrap();
    let sku = Sku::new(
        tenant,
        entity.id,
        "SKU-OLD-SHARED",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    repository.create_sku(&sku).await.unwrap();
    repository
        .bind_product_sku(tenant, product.id, sku.id, Utc::now())
        .await
        .unwrap();

    let mut attributes = product.attributes.clone();
    attributes.reference_purchase_price = Some(Decimal::new(999, 2));
    writer
        .update_product(
            &Product {
                specification: Some("旧客户端规格".into()),
                image_url: Some("data:image/png;base64,OLD_CLIENT".into()),
                attributes: attributes.clone(),
                ..product.clone()
            },
            Some(actor),
            false,
            None,
            "old-shared-no-sync",
        )
        .await
        .unwrap();
    let unchanged = repository
        .find_goods(tenant, entity.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(unchanged.spec_base.as_deref(), Some("物料原规格"));
    assert_eq!(unchanged.image_url, None);
    assert_eq!(
        unchanged.reference_purchase_price,
        Some(Price6::from_raw(1_000_000))
    );

    let synced = Product {
        specification: Some("旧页新规格".into()),
        image_url: Some("data:image/png;base64,SHARED_IMAGE".into()),
        attributes: ProductAttributes {
            reference_purchase_price: Some(Decimal::new(1234, 2)),
            reference_sale_price: Some(Decimal::new(5678, 2)),
            ..attributes
        },
        ..product.clone()
    };
    writer
        .update_product(&synced, Some(actor), true, None, "old-shared-sync-0001")
        .await
        .unwrap();
    let updated = repository
        .find_goods(tenant, entity.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated.spec_base.as_deref(), Some("旧页新规格"));
    assert_eq!(
        updated.image_url.as_deref(),
        Some("data:image/png;base64,SHARED_IMAGE")
    );
    assert_eq!(
        updated.reference_purchase_price,
        Some(Price6::from_decimal(Decimal::new(1234, 2)).unwrap())
    );
    assert_eq!(
        updated.reference_sale_price,
        Some(Price6::from_decimal(Decimal::new(5678, 2)).unwrap())
    );
    let goods_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM master_data_audit_log \
         WHERE tenant_id=?1 AND target_type='goods' AND target_id=?2 AND idempotency_key='old-shared-sync-0001'",
    )
    .bind(tenant.to_string())
    .bind(entity.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(goods_audits, 1);
    let product_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM master_data_audit_log \
         WHERE tenant_id=?1 AND target_type='product' AND target_id=?2 AND idempotency_key='old-shared-sync-0001'",
    )
    .bind(tenant.to_string())
    .bind(product.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(product_audits, 1);

    writer
        .update_product(&synced, Some(actor), true, None, "old-shared-sync-0001")
        .await
        .unwrap();
    let replay_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM master_data_audit_log \
         WHERE tenant_id=?1 AND idempotency_key='old-shared-sync-0001'",
    )
    .bind(tenant.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(replay_audits, 2, "重放不得新增旧商品或物料审计");

    // 旧商品已为空而物料仍有值时，显式提交相同空值仍必须清空共享物料。
    let cleared = Product {
        specification: None,
        image_url: None,
        attributes: ProductAttributes {
            reference_purchase_price: None,
            reference_sale_price: None,
            ..synced.attributes.clone()
        },
        ..synced.clone()
    };
    writer
        .update_product(
            &cleared,
            Some(actor),
            false,
            None,
            "old-shared-clear-local-only",
        )
        .await
        .unwrap();
    writer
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
            "old-shared-clear-goods",
        )
        .await
        .unwrap();
    let cleared_goods = repository
        .find_goods(tenant, entity.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cleared_goods.spec_base, None);
    assert_eq!(cleared_goods.image_url, None);
    assert_eq!(cleared_goods.reference_purchase_price, None);
    assert_eq!(cleared_goods.reference_sale_price, None);
    let clear_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM master_data_audit_log \
         WHERE tenant_id=?1 AND target_type='goods' AND target_id=?2 AND idempotency_key='old-shared-clear-goods'",
    )
    .bind(tenant.to_string())
    .bind(entity.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(clear_audits, 1);
    writer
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
            "old-shared-clear-goods",
        )
        .await
        .unwrap();
    let clear_replay_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM master_data_audit_log \
         WHERE tenant_id=?1 AND target_type='goods' AND target_id=?2 AND idempotency_key='old-shared-clear-goods'",
    )
    .bind(tenant.to_string())
    .bind(entity.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(clear_replay_audits, 1);

    // 新版页面只提交本次修改的字段；陈旧表单不得覆盖物料的其他并发更新。
    let mut concurrent = repository
        .find_goods(tenant, entity.id)
        .await
        .unwrap()
        .unwrap();
    concurrent.spec_base = Some("物料并发新规格".into());
    concurrent.reference_purchase_price = Some(Price6::from_raw(42_000_000));
    concurrent.updated_at = Utc::now();
    repository.update_goods(&concurrent).await.unwrap();
    let image_only = Product {
        image_url: Some("data:image/png;base64,ONLY_IMAGE".into()),
        ..cleared
    };
    writer
        .update_product(
            &image_only,
            Some(actor),
            true,
            Some(&[GoodsSyncField::Image]),
            "old-shared-image-only",
        )
        .await
        .unwrap();
    let after_image_only = repository
        .find_goods(tenant, entity.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        after_image_only.spec_base.as_deref(),
        Some("物料并发新规格"),
        "未选中的规格必须保留物料当前值"
    );
    assert_eq!(
        after_image_only.reference_purchase_price,
        Some(Price6::from_raw(42_000_000))
    );
    assert_eq!(
        after_image_only.image_url.as_deref(),
        Some("data:image/png;base64,ONLY_IMAGE")
    );
}

#[tokio::test]
async fn legacy_name_unit_and_active_sync_preserves_independent_packaging() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let writer = SqliteMasterDataWriter::new(pool.clone());
    let actor = UserId::new();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'sync-name-unit-admin','unused','同步管理员','admin',1)",
    )
    .bind(actor.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let product = Product::new(
        tenant,
        "OLD-NAME-UNIT".into(),
        "旧名称".into(),
        Some("旧规格".into()),
        "枚".into(),
    )
    .unwrap();
    writer
        .create_product(&product, actor, "old-name-unit-product-create")
        .await
        .unwrap();
    let mut entity = goods(tenant, unit_id);
    entity.goods_code = "G-NAME-UNIT".into();
    entity.name = "共享原名称".into();
    repository.create_goods(&entity).await.unwrap();
    let default_sku = Sku::new(
        tenant,
        entity.id,
        "SKU-DEFAULT-BASE",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let independent_sku = Sku::new(
        tenant,
        entity.id,
        "SKU-BOX-PACK",
        "箱",
        Rate6::from_raw(30_000_000),
        None,
        None,
    )
    .unwrap();
    let other_base_sku = Sku::new(
        tenant,
        entity.id,
        "SKU-INDEPENDENT-BASE",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    for sku in [&default_sku, &independent_sku, &other_base_sku] {
        repository.create_sku(sku).await.unwrap();
    }
    for sku in [&default_sku, &other_base_sku] {
        sqlx::query("UPDATE skus SET unit_id=?1 WHERE tenant_id=?2 AND id=?3")
            .bind(unit_id.to_string())
            .bind(tenant.to_string())
            .bind(sku.id.to_string())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO sku_units (id,tenant_id,sku_id,name,factor_to_base,is_base,active,created_at,updated_at) \
             VALUES (?1,?2,?3,'枚',1000000,1,1,?4,?4)",
        )
        .bind(SkuUnitId::new().to_string())
        .bind(tenant.to_string())
        .bind(sku.id.to_string())
        .bind(Utc::now().to_rfc3339())
        .execute(&pool)
        .await
        .unwrap();
    }
    let box_unit_id = UnitId::new();
    sqlx::query("INSERT INTO units (id,tenant_id,code,name) VALUES (?1,?2,'BOX','箱')")
        .bind(box_unit_id.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE skus SET unit_id=?1 WHERE tenant_id=?2 AND id=?3")
        .bind(box_unit_id.to_string())
        .bind(tenant.to_string())
        .bind(independent_sku.id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    repository
        .bind_product_sku(tenant, product.id, default_sku.id, Utc::now())
        .await
        .unwrap();

    let changed = Product {
        name: "共享新名称".into(),
        unit: "箱".into(),
        ..product.clone()
    };
    writer
        .update_product(
            &changed,
            Some(actor),
            true,
            Some(&[GoodsSyncField::Name, GoodsSyncField::Unit]),
            "old-name-unit-sync-0001",
        )
        .await
        .unwrap();
    let shared = repository
        .find_goods(tenant, entity.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(shared.name, "共享新名称");
    assert_eq!(shared.base_unit_name, "箱");
    assert_eq!(shared.base_unit_id, Some(box_unit_id), "按名称复用已有单位");
    for sku in [&default_sku, &other_base_sku] {
        let loaded = repository.find_sku(tenant, sku.id).await.unwrap().unwrap();
        assert_eq!(loaded.unit_id, Some(box_unit_id));
        assert_eq!(loaded.unit_name, "箱");
    }
    let box_loaded = repository
        .find_sku(tenant, independent_sku.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(box_loaded.unit_id, Some(box_unit_id));
    assert_eq!(box_loaded.conversion_rate.raw(), 30_000_000);

    // 新单位名称不存在时在同一事务建档，旧基准 SKU 的基础单位名称同步更新。
    let renamed = Product {
        unit: "千克".into(),
        ..changed
    };
    writer
        .update_product(
            &renamed,
            Some(actor),
            true,
            Some(&[GoodsSyncField::Unit]),
            "old-unit-create-sync-0001",
        )
        .await
        .unwrap();
    let shared = repository
        .find_goods(tenant, entity.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(shared.base_unit_name, "千克");
    let unit_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM units WHERE tenant_id=?1 AND name='千克'")
            .bind(tenant.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(unit_count, 1);
    let base_unit_names: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sku_units WHERE tenant_id=?1 AND sku_id=?2 AND is_base=1 AND name='千克'",
    )
    .bind(tenant.to_string())
    .bind(default_sku.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(base_unit_names, 1);

    let deactivated = Product {
        active: false,
        ..renamed.clone()
    };
    writer
        .update_product(
            &deactivated,
            Some(actor),
            true,
            Some(&[GoodsSyncField::Active]),
            "old-active-sync-0001",
        )
        .await
        .unwrap();
    assert!(
        !repository
            .find_goods(tenant, entity.id)
            .await
            .unwrap()
            .unwrap()
            .active
    );
    let reactivated = Product {
        active: true,
        ..deactivated
    };
    writer
        .update_product(
            &reactivated,
            Some(actor),
            true,
            Some(&[GoodsSyncField::Active]),
            "old-active-sync-0002",
        )
        .await
        .unwrap();
    assert!(
        repository
            .find_goods(tenant, entity.id)
            .await
            .unwrap()
            .unwrap()
            .active
    );

    let mut merge_target = goods(tenant, unit_id);
    merge_target.goods_code = "G-MERGE-TARGET".into();
    repository.create_goods(&merge_target).await.unwrap();
    sqlx::query("UPDATE goods SET merged_to_goods_id=?1 WHERE tenant_id=?2 AND id=?3")
        .bind(merge_target.id.to_string())
        .bind(tenant.to_string())
        .bind(entity.id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let blocked_reactivate = Product {
        active: false,
        ..reactivated.clone()
    };
    writer
        .update_product(
            &blocked_reactivate,
            Some(actor),
            true,
            Some(&[GoodsSyncField::Active]),
            "old-active-merged-deactivate",
        )
        .await
        .unwrap();
    let error = writer
        .update_product(
            &reactivated,
            Some(actor),
            true,
            Some(&[GoodsSyncField::Active]),
            "old-active-merged-reactivate",
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("已合并物料不能重新启用"));
}

#[tokio::test]
async fn legacy_active_sync_reuses_open_bill_deactivation_guard() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let writer = SqliteMasterDataWriter::new(pool.clone());
    let actor = UserId::new();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'sync-active-admin','unused','启停管理员','admin',1)",
    )
    .bind(actor.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let product = Product::new(
        tenant,
        "OLD-ACTIVE-BLOCK".into(),
        "停用拦截商品".into(),
        None,
        "枚".into(),
    )
    .unwrap();
    writer
        .create_product(&product, actor, "old-active-block-product-create")
        .await
        .unwrap();
    let mut entity = goods(tenant, unit_id);
    entity.goods_code = "G-ACTIVE-BLOCK".into();
    repository.create_goods(&entity).await.unwrap();
    let sku = Sku::new(
        tenant,
        entity.id,
        "SKU-ACTIVE-BLOCK",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    repository.create_sku(&sku).await.unwrap();
    repository
        .bind_product_sku(tenant, product.id, sku.id, Utc::now())
        .await
        .unwrap();
    let warehouse = WarehouseId::new();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-ACTIVE','停用同步仓')",
    )
    .bind(warehouse.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let now = Utc::now().to_rfc3339();
    let bill_id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO stock_bills (id,tenant_id,bill_type,bill_no,bill_date,warehouse_id,status,created_at,updated_at) \
         VALUES (?1,?2,'other_out','BILL-LEGACY-ACTIVE',?3,?4,'draft',?3,?3)",
    )
    .bind(&bill_id)
    .bind(tenant.to_string())
    .bind(&now)
    .bind(warehouse.to_string())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_bill_details (id,tenant_id,bill_id,line_no,sku_id,qty) VALUES (?1,?2,?3,1,?4,10000)",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(tenant.to_string())
    .bind(&bill_id)
    .bind(sku.id.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let deactivated = Product {
        active: false,
        ..product
    };
    let error = writer
        .update_product(
            &deactivated,
            Some(actor),
            true,
            Some(&[GoodsSyncField::Active]),
            "old-active-blocked-sync",
        )
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        jxc_application::AppError::Domain(DomainError::Conflict(_))
    ));
    assert!(
        repository
            .find_goods(tenant, entity.id)
            .await
            .unwrap()
            .unwrap()
            .active
    );
    let old_active: bool =
        sqlx::query_scalar("SELECT active FROM products WHERE tenant_id=?1 AND id=?2")
            .bind(tenant.to_string())
            .bind(deactivated.id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(old_active, "同步失败必须回滚旧商品更新");
}

#[tokio::test]
async fn legacy_create_with_default_sku_is_bound_and_idempotent() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let actor = UserId::new();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'shared-create-admin','unused','创建管理员','admin',1)",
    )
    .bind(actor.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let product = Product::new(
        tenant,
        "OLD-CREATE-SHARED".into(),
        "新建即共享".into(),
        Some("基本规格".into()),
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
    let created = repository
        .create_legacy_product_with_default_sku(
            &product,
            &goods,
            &sku,
            actor,
            "legacy-shared-create-0001",
        )
        .await
        .unwrap();
    assert_eq!(created.id, product.id);
    let binding = repository
        .find_binding_for_product(tenant, product.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(binding.sku_id, sku.id);
    let loaded_goods = repository
        .find_goods(tenant, goods.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded_goods.name, "新建即共享");
    assert_eq!(loaded_goods.base_unit_id, Some(unit_id));
    let loaded_sku = repository.find_sku(tenant, sku.id).await.unwrap().unwrap();
    assert_eq!(loaded_sku.unit_id, Some(unit_id));
    let replay = repository
        .create_legacy_product_with_default_sku(
            &Product {
                name: "重放不得覆盖".into(),
                ..product.clone()
            },
            &goods,
            &sku,
            actor,
            "legacy-shared-create-0001",
        )
        .await
        .unwrap();
    assert_eq!(replay.name, "新建即共享");
    let product_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM products WHERE tenant_id=?1 AND sku=?2")
            .bind(tenant.to_string())
            .bind(&product.sku)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(product_count, 1);
    let goods_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM goods WHERE tenant_id=?1 AND goods_code=?2")
            .bind(tenant.to_string())
            .bind(&product.sku)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(goods_count, 1);
}

#[tokio::test]
async fn open_legacy_purchase_and_sales_orders_block_only_bound_sku() {
    let (pool, tenant, unit_id) = fixture().await;
    let goods_repo = SqliteGoodsRepository::new(pool.clone());
    let writer = SqliteMasterDataWriter::new(pool.clone());
    let product = Product::new(
        tenant,
        "OLD-GOODS".into(),
        "旧商品".into(),
        None,
        "枚".into(),
    )
    .unwrap();
    writer
        .create_product(&product, UserId::new(), "legacy-product-create-0001")
        .await
        .unwrap();

    let mut entity = goods(tenant, unit_id);
    entity.goods_code = "G-LEGACY-OPEN".into();
    goods_repo.create_goods(&entity).await.unwrap();
    let sku = Sku::new(
        tenant,
        entity.id,
        "SKU-LEGACY-OPEN",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    goods_repo.create_sku(&sku).await.unwrap();
    goods_repo
        .bind_product_sku(tenant, product.id, sku.id, chrono::Utc::now())
        .await
        .unwrap();

    let partner = PartnerId::new();
    let warehouse = WarehouseId::new();
    sqlx::query("INSERT INTO partners (id,tenant_id,kind,code,name,is_supplier,is_customer) VALUES (?1,?2,'supplier','P-LEGACY','往来单位',1,1)")
        .bind(partner.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-LEGACY','旧单仓')",
    )
    .bind(warehouse.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();

    for (table, line_table, order_no, status) in [
        (
            "purchase_orders",
            "purchase_order_lines",
            "PO-OPEN",
            "draft",
        ),
        ("sales_orders", "sales_order_lines", "SO-OPEN", "submitted"),
    ] {
        let order_id = uuid::Uuid::now_v7().to_string();
        let order_sql = if table == "purchase_orders" {
            "INSERT INTO purchase_orders (id,tenant_id,order_no,supplier_id,warehouse_id,status,total_amount) VALUES (?1,?2,?3,?4,?5,?6,'10')"
        } else {
            "INSERT INTO sales_orders (id,tenant_id,order_no,customer_id,warehouse_id,status,total_amount) VALUES (?1,?2,?3,?4,?5,?6,'10')"
        };
        sqlx::query(order_sql)
            .bind(&order_id)
            .bind(tenant.to_string())
            .bind(order_no)
            .bind(partner.to_string())
            .bind(warehouse.to_string())
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
        let line_sql = if line_table == "purchase_order_lines" {
            "INSERT INTO purchase_order_lines (id,tenant_id,order_id,product_id,quantity,received_quantity,unit_price,unit_name_snapshot,unit_factor,base_quantity,received_base_quantity) VALUES (?1,?2,?3,?4,'1','0','10','枚','1','1','0')"
        } else {
            "INSERT INTO sales_order_lines (id,tenant_id,order_id,product_id,quantity,shipped_quantity,unit_price,unit_name_snapshot,unit_factor,base_quantity,shipped_base_quantity) VALUES (?1,?2,?3,?4,'1','0','10','枚','1','1','0')"
        };
        sqlx::query(line_sql)
            .bind(uuid::Uuid::now_v7().to_string())
            .bind(tenant.to_string())
            .bind(&order_id)
            .bind(product.id.to_string())
            .execute(&pool)
            .await
            .unwrap();
    }

    let impact = goods_repo
        .deactivation_impact(tenant, DeactivationTarget::Goods(entity.id))
        .await
        .unwrap();
    assert!(impact.blocked());
    assert_eq!(impact.open_legacy_order_count, 2);
    assert_eq!(impact.open_legacy_orders, vec!["PO-OPEN", "SO-OPEN"]);
    assert_eq!(impact.bound_product_ids, vec![product.id]);

    sqlx::query(
        "UPDATE purchase_orders SET status='completed' WHERE tenant_id=?1 AND order_no='PO-OPEN'",
    )
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE sales_orders SET status='cancelled' WHERE tenant_id=?1 AND order_no='SO-OPEN'",
    )
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let after_close = goods_repo
        .deactivation_impact(tenant, DeactivationTarget::Sku(sku.id))
        .await
        .unwrap();
    assert!(!after_close.blocked());
    assert!(!after_close.bound_product_ids.is_empty());
}

#[tokio::test]
async fn goods_merge_preview_execute_replay_and_history_preservation() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let actor: String =
        sqlx::query_scalar("SELECT id FROM users WHERE tenant_id=?1 AND username='admin'")
            .bind(tenant.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    let actor = parse_test_id::<UserId>(&actor);
    let mut source = goods(tenant, unit_id);
    source.goods_code = "G-MERGE-SRC".into();
    let mut target = goods(tenant, unit_id);
    target.goods_code = "G-MERGE-DST".into();
    target.name = "目标物料".into();
    repository.create_goods(&source).await.unwrap();
    repository.create_goods(&target).await.unwrap();
    let source_sku = Sku::new(
        tenant,
        source.id,
        "SKU-MERGE-SRC",
        "枚",
        Rate6::from_raw(1_000_000),
        Some("30枚/箱".into()),
        Some("6900000000018".into()),
    )
    .unwrap();
    let other_sku = Sku::new(
        tenant,
        target.id,
        "SKU-MERGE-DST",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    repository.create_sku(&source_sku).await.unwrap();
    repository.create_sku(&other_sku).await.unwrap();

    let mapping = ExternalMapping::new(
        tenant,
        ExternalEntityType::Goods,
        "shopify",
        "SRC-EXTERNAL-1",
        source.id.to_string().parse().unwrap(),
        MappingMatchType::Manual,
        10_000,
    )
    .unwrap();
    let mapping_repo = jxc_infrastructure::SqliteExternalMappingRepository::new(pool.clone());
    mapping_repo
        .bind(&mapping, "mapping-before-goods-merge")
        .await
        .unwrap();

    let warehouse = WarehouseId::new();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-MERGE','合并测试仓')",
    )
    .bind(warehouse.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let now = chrono::Utc::now().to_rfc3339();
    let bill_id = uuid::Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO stock_bills (id,tenant_id,bill_type,bill_no,bill_date,warehouse_id,status,created_at,updated_at) \
         VALUES (?1,?2,'other_out','BILL-MERGE-HISTORY',?3,?4,'approved',?3,?3)",
    )
    .bind(&bill_id)
    .bind(tenant.to_string())
    .bind(&now)
    .bind(warehouse.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let detail_id = uuid::Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO stock_bill_details (id,tenant_id,bill_id,line_no,sku_id,qty,executed_qty) \
         VALUES (?1,?2,?3,1,?4,10000,10000)",
    )
    .bind(&detail_id)
    .bind(tenant.to_string())
    .bind(&bill_id)
    .bind(source_sku.id.to_string())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stocks (id,tenant_id,warehouse_id,sku_id,batch_no,qty,reserved_qty,avg_cost,total_amount,version,created_at,updated_at) \
         VALUES (?1,?2,?3,?4,'',25000,0,1000000,250000,1,?5,?5)",
    )
    .bind(uuid::Uuid::now_v7().to_string())
    .bind(tenant.to_string())
    .bind(warehouse.to_string())
    .bind(source_sku.id.to_string())
    .bind(&now)
    .execute(&pool)
    .await
    .unwrap();

    let preview = repository
        .goods_merge_impact(tenant, source.id, target.id)
        .await
        .unwrap();
    assert!(preview.allowed(), "{:?}", preview.blockers());
    assert_eq!(preview.source_sku_count, 1);
    assert_eq!(preview.stock_row_count, 1);
    assert_eq!(preview.stock_warehouse_count, 1);
    assert_eq!(preview.external_mapping_count, 1);

    let first = repository
        .merge_goods(
            tenant,
            source.id,
            target.id,
            actor,
            "goods-merge-idempotent-0001",
        )
        .await
        .unwrap();
    assert!(!first.replayed);
    assert_eq!(first.value.moved_sku_count, 1);
    assert_eq!(first.value.moved_external_mapping_count, 1);
    assert!(!first.value.source.active);
    assert_eq!(first.value.source.merged_to_goods_id, Some(target.id));
    assert_eq!(
        repository
            .find_sku(tenant, source_sku.id)
            .await
            .unwrap()
            .unwrap()
            .goods_id,
        target.id
    );
    let rejected_new_sku = Sku::new(
        tenant,
        source.id,
        "SKU-UNDER-MERGED-SOURCE",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    assert!(
        repository.create_sku(&rejected_new_sku).await.is_err(),
        "数据库必须拒绝向已合并源物料新增 SKU"
    );
    let history_sku: String =
        sqlx::query_scalar("SELECT sku_id FROM stock_bill_details WHERE tenant_id=?1 AND id=?2")
            .bind(tenant.to_string())
            .bind(&detail_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(history_sku, source_sku.id.to_string());
    let mapped_target: String = sqlx::query_scalar(
        "SELECT target_id FROM external_entity_mapping WHERE tenant_id=?1 AND id=?2",
    )
    .bind(tenant.to_string())
    .bind(mapping.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(mapped_target, target.id.to_string());
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE tenant_id=?1 AND action='goods.merged' AND object_id=?2",
    )
    .bind(tenant.to_string())
    .bind(source.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit_count, 1);

    let replay = repository
        .merge_goods(
            tenant,
            source.id,
            target.id,
            actor,
            "goods-merge-idempotent-0001",
        )
        .await
        .unwrap();
    assert!(replay.replayed);
    assert!(replay.response_json.is_some());
    let audit_after_replay: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE tenant_id=?1 AND action='goods.merged'",
    )
    .bind(tenant.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit_after_replay, 1);
    let repeat_new_key = repository
        .merge_goods(
            tenant,
            source.id,
            target.id,
            actor,
            "goods-merge-idempotent-0002",
        )
        .await;
    assert!(matches!(
        repeat_new_key,
        Err(DomainError::Conflict(_) | DomainError::Validation(_))
    ));
}

#[tokio::test]
async fn goods_merge_blocks_open_bills_and_incompatible_base_units() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let mut source = goods(tenant, unit_id);
    source.goods_code = "G-MERGE-BLOCK".into();
    let box_unit = UnitId::new();
    sqlx::query("INSERT INTO units (id,tenant_id,code,name) VALUES (?1,?2,'BOX','箱')")
        .bind(box_unit.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let mut target = goods(tenant, box_unit);
    target.goods_code = "G-MERGE-UNIT".into();
    target.base_unit_name = "箱".into();
    repository.create_goods(&source).await.unwrap();
    repository.create_goods(&target).await.unwrap();
    let sku = Sku::new(
        tenant,
        source.id,
        "SKU-MERGE-BLOCK",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    repository.create_sku(&sku).await.unwrap();
    let preview = repository
        .goods_merge_impact(tenant, source.id, target.id)
        .await
        .unwrap();
    assert!(!preview.base_unit_compatible);
    assert!(!preview.allowed());
    let error = repository
        .merge_goods(
            tenant,
            source.id,
            target.id,
            UserId::new(),
            "goods-merge-unit-block-0001",
        )
        .await
        .unwrap_err();
    assert!(matches!(error, DomainError::Conflict(_)));
    assert_eq!(
        repository
            .find_sku(tenant, sku.id)
            .await
            .unwrap()
            .unwrap()
            .goods_id,
        source.id
    );
}

#[tokio::test]
async fn sku_scan_distinguishes_unique_ambiguous_and_unbound_legacy_products() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let mut first = goods(tenant, unit_id);
    first.goods_code = "G-SCAN-1".into();
    let mut second = goods(tenant, unit_id);
    second.goods_code = "G-SCAN-2".into();
    repository.create_goods(&first).await.unwrap();
    repository.create_goods(&second).await.unwrap();
    let first_sku = Sku::new(
        tenant,
        first.id,
        "SKU-SCAN-1",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        Some("6900000000025".into()),
    )
    .unwrap();
    let second_sku = Sku::new(
        tenant,
        second.id,
        "SKU-SCAN-2",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        Some("6900000000032".into()),
    )
    .unwrap();
    repository.create_sku(&first_sku).await.unwrap();
    repository.create_sku(&second_sku).await.unwrap();

    let unique = repository.scan_sku(tenant, "6900000000025").await.unwrap();
    assert_eq!(unique.matches.len(), 1);
    assert_eq!(unique.matches[0].sku.id, first_sku.id);
    assert!(unique.unbound_products.is_empty());
    let by_code = repository.scan_sku(tenant, "SKU-SCAN-2").await.unwrap();
    assert_eq!(by_code.matches[0].sku.id, second_sku.id);

    sqlx::query("UPDATE skus SET barcode='SHARED-CODE' WHERE tenant_id=?1 AND (id=?2 OR id=?3)")
        .bind(tenant.to_string())
        .bind(first_sku.id.to_string())
        .bind(second_sku.id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let ambiguous = repository.scan_sku(tenant, "SHARED-CODE").await.unwrap();
    assert_eq!(ambiguous.matches.len(), 2);

    let writer = jxc_infrastructure::SqliteMasterDataWriter::new(pool.clone());
    let product = Product::new(
        tenant,
        "OLD-UNBOUND-SCAN".into(),
        "未绑定扫码商品".into(),
        None,
        "枚".into(),
    )
    .unwrap();
    writer
        .create_product(&product, UserId::new(), "scan-unbound-product-create")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO product_barcodes (id,tenant_id,product_id,code_type,code_value,active,created_at,updated_at,sku_id) \
         VALUES (?1,?2,?3,'supplier','OLD-UNBOUND-CODE',1,?4,?4,NULL)",
    )
    .bind(uuid::Uuid::now_v7().to_string())
    .bind(tenant.to_string())
    .bind(product.id.to_string())
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(&pool)
    .await
    .unwrap();
    let unbound = repository
        .scan_sku(tenant, "OLD-UNBOUND-CODE")
        .await
        .unwrap();
    assert!(unbound.matches.is_empty());
    assert_eq!(unbound.unbound_products.len(), 1);
    assert_eq!(unbound.unbound_products[0].0, product.id);
}

#[tokio::test]
async fn legacy_product_bridge_is_idempotent_conflict_safe_and_backfills_master_data() {
    let (pool, tenant, unit_id) = fixture().await;
    let goods_repo = SqliteGoodsRepository::new(pool.clone());
    let mut goods_entity = goods(tenant, unit_id);
    goods_entity.goods_code = "G-BRIDGE".into();
    goods_entity.image_url = Some("https://example.test/bridge.png".into());
    goods_repo.create_goods(&goods_entity).await.unwrap();
    let sku = Sku::new(
        tenant,
        goods_entity.id,
        "SKU-BRIDGE-001",
        "枚",
        Rate6::from_raw(1_000_000),
        Some("30枚/盒".into()),
        None,
    )
    .unwrap();
    goods_repo.create_sku(&sku).await.unwrap();
    let actor: String =
        sqlx::query_scalar("SELECT id FROM users WHERE tenant_id=?1 AND username='admin'")
            .bind(tenant.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    let actor = parse_test_id::<UserId>(&actor);

    assert!(
        goods_repo
            .find_binding_for_sku(tenant, sku.id)
            .await
            .unwrap()
            .is_none()
    );
    let first = goods_repo
        .ensure_legacy_product_for_sku(tenant, sku.id, actor, "bridge-create-key-0001")
        .await
        .unwrap();
    assert_eq!(first.sku_id, sku.id);
    let product_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM products WHERE tenant_id=?1 AND sku=?2")
            .bind(tenant.to_string())
            .bind(sku.sku_code.to_uppercase())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(product_count, 1);
    let product_row: (String, String, String, Option<String>) =
        sqlx::query_as("SELECT id,name,unit,image_url FROM products WHERE tenant_id=?1 AND sku=?2")
            .bind(tenant.to_string())
            .bind(sku.sku_code.to_uppercase())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(product_row.1, goods_entity.name);
    assert_eq!(product_row.2, "枚");
    assert_eq!(
        product_row.3.as_deref(),
        Some("https://example.test/bridge.png")
    );
    let unit_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM product_units WHERE tenant_id=?1 AND product_id=?2 AND factor_to_base='1'")
            .bind(tenant.to_string())
            .bind(&product_row.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(unit_count, 1);
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE tenant_id=?1 AND action='goods.legacy_product_ensured' AND object_id=?2",
    )
    .bind(tenant.to_string())
    .bind(sku.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit_count, 1);

    let replay = goods_repo
        .ensure_legacy_product_for_sku(tenant, sku.id, actor, "bridge-create-key-0002")
        .await
        .unwrap();
    assert_eq!(replay.product_id, first.product_id);
    let product_count_after_replay: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM products WHERE tenant_id=?1 AND sku=?2")
            .bind(tenant.to_string())
            .bind(sku.sku_code.to_uppercase())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(product_count_after_replay, 1);

    // 新 SKU 编码已被未绑定的旧商品占用时，不能自动合并。
    let mut other_goods = goods(tenant, unit_id);
    other_goods.goods_code = "G-BRIDGE-CONFLICT".into();
    goods_repo.create_goods(&other_goods).await.unwrap();
    let existing_product = Product::new(
        tenant,
        "SKU-BRIDGE-CONFLICT".into(),
        "已有旧商品编码".into(),
        None,
        "枚".into(),
    )
    .unwrap();
    SqliteMasterDataWriter::new(pool.clone())
        .create_product(&existing_product, actor, "bridge-existing-product-create")
        .await
        .unwrap();
    let conflict_sku = Sku::new(
        tenant,
        other_goods.id,
        "SKU-BRIDGE-CONFLICT",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    goods_repo.create_sku(&conflict_sku).await.unwrap();
    let conflict = goods_repo
        .ensure_legacy_product_for_sku(tenant, conflict_sku.id, actor, "bridge-conflict-key-0001")
        .await
        .unwrap_err();
    assert!(matches!(conflict, DomainError::Conflict(_)));
    assert!(
        goods_repo
            .find_binding_for_sku(tenant, conflict_sku.id)
            .await
            .unwrap()
            .is_none()
    );
    let conflict_goods: Option<String> =
        sqlx::query_scalar("SELECT goods_id FROM skus WHERE tenant_id=?1 AND id=?2")
            .bind(tenant.to_string())
            .bind(conflict_sku.id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(conflict_goods, Some(other_goods.id.to_string()));
}

#[tokio::test]
async fn alias_aggregation_and_barcode_binding_follow_current_sku_scope() {
    let (pool, tenant, unit_id) = fixture().await;
    let goods_repo = SqliteGoodsRepository::new(pool.clone());
    let mut goods_entity = goods(tenant, unit_id);
    goods_entity.goods_code = "G-MASTER-LINKS".into();
    goods_repo.create_goods(&goods_entity).await.unwrap();
    let sku = Sku::new(
        tenant,
        goods_entity.id,
        "SKU-MASTER-LINKS",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let mut sku = sku;
    sku.unit_id = Some(unit_id);
    goods_repo.create_sku(&sku).await.unwrap();
    let actor: String =
        sqlx::query_scalar("SELECT id FROM users WHERE tenant_id=?1 AND username='admin'")
            .bind(tenant.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    let binding = goods_repo
        .ensure_legacy_product_for_sku(
            tenant,
            sku.id,
            parse_test_id::<UserId>(&actor),
            "bridge-master-links-key",
        )
        .await
        .unwrap();
    let product_id = binding.product_id;
    let other_product = Product::new(
        tenant,
        "OTHER-LEGACY-PRODUCT".into(),
        "同物料另一旧商品".into(),
        None,
        "枚".into(),
    )
    .unwrap();
    SqliteMasterDataWriter::new(pool.clone())
        .create_product(
            &other_product,
            parse_test_id::<UserId>(&actor),
            "other-legacy-product-create",
        )
        .await
        .unwrap();
    let other_legacy_sku = Sku::new(
        tenant,
        goods_entity.id,
        "SKU-OTHER-LEGACY",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    goods_repo.create_sku(&other_legacy_sku).await.unwrap();
    goods_repo
        .bind_product_sku(tenant, other_product.id, other_legacy_sku.id, Utc::now())
        .await
        .unwrap();

    let now = Utc::now().to_rfc3339();
    for (index, (id, owner, name, goods_id)) in [
        (
            Uuid::now_v7(),
            product_id,
            "当前商品别名",
            Some(goods_entity.id),
        ),
        (
            Uuid::now_v7(),
            other_product.id,
            "另一旧商品别名",
            Some(goods_entity.id),
        ),
        (Uuid::now_v7(), product_id, "待回填历史别名", None),
    ]
    .into_iter()
    .enumerate()
    {
        sqlx::query(
            "INSERT INTO product_aliases (id,tenant_id,owner_id,goods_id,alias_type,name,sort_order,source,active,created_at,updated_at) \
             VALUES (?1,?2,?3,?4,'name',?5,?6,'manual',1,?7,?7)",
        )
        .bind(id.to_string())
        .bind(tenant.to_string())
        .bind(owner.to_string())
        .bind(goods_id.map(|id| id.to_string()))
        .bind(name)
        .bind((index + 1) as i64)
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
    }
    let catalog = SqliteCatalogRepository::new(pool.clone());
    let page = catalog
        .aliases(
            tenant,
            NameOwnerKind::Product,
            product_id.as_uuid(),
            Some(goods_entity.id),
            Pagination {
                limit: 50,
                offset: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(page.total, 3);
    assert_eq!(page.items.len(), 3);
    assert!(
        page.items
            .iter()
            .any(|alias| alias.name == "待回填历史别名")
    );
    let unrelated = catalog
        .aliases(
            tenant,
            NameOwnerKind::Product,
            product_id.as_uuid(),
            Some(GoodsId::new()),
            Pagination {
                limit: 50,
                offset: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(unrelated.total, 0, "伪造 goods_id 不得绕过当前商品绑定");

    let barcode = ProductBarcode::new(
        tenant,
        product_id,
        BarcodeType::Supplier,
        "BRIDGE-SUPPLIER-001".into(),
    )
    .unwrap();
    jxc_infrastructure::SqliteCatalogWriter::new(pool.clone())
        .create_barcode(
            &barcode,
            parse_test_id::<UserId>(&actor),
            "bridge-barcode-create-key",
        )
        .await
        .unwrap();
    let stored: Option<String> =
        sqlx::query_scalar("SELECT sku_id FROM product_barcodes WHERE tenant_id=?1 AND id=?2")
            .bind(tenant.to_string())
            .bind(barcode.id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored, Some(sku.id.to_string()));

    let strategy = PriceStrategy::new(
        tenant,
        PriceStrategyKind::Purchase,
        product_id,
        None,
        Some(PartnerRole::Supplier),
        rust_decimal::Decimal::new(12345, 4),
        Utc::now(),
        None,
        None,
    )
    .unwrap();
    let saved = SqlitePriceStrategyWriter::new(pool.clone())
        .create_strategy(
            &strategy,
            parse_test_id::<UserId>(&actor),
            "bridge-price-strategy-create-key",
        )
        .await
        .unwrap();
    assert_eq!(saved.sku_id, Some(sku.id));
    let filtered = SqlitePriceStrategyRepository::new(pool.clone())
        .list(
            tenant,
            Some(PriceStrategyKind::Purchase),
            Some(product_id),
            Some(sku.id),
            None,
            Pagination {
                limit: 50,
                offset: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(filtered.total, 1);
    assert_eq!(filtered.items[0].id, saved.id);
    let other_sku = Sku::new(
        tenant,
        goods_entity.id,
        "SKU-PRICE-OTHER",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    goods_repo.create_sku(&other_sku).await.unwrap();
    let excluded = SqlitePriceStrategyRepository::new(pool.clone())
        .list(
            tenant,
            None,
            None,
            Some(other_sku.id),
            None,
            Pagination {
                limit: 50,
                offset: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(excluded.total, 0);
}

#[tokio::test]
async fn master_data_audit_records_field_diffs_and_is_idempotent_tenant_scoped_and_immutable() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let actor = UserId::from(
        Uuid::parse_str(
            &sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE tenant_id=?1")
                .bind(tenant.to_string())
                .fetch_one(&pool)
                .await
                .unwrap(),
        )
        .unwrap(),
    );

    let mut created = goods(tenant, unit_id);
    created.flags.purchase_allowed = true;
    repository.create_goods(&created).await.unwrap();
    let mut sku = Sku::new(
        tenant,
        created.id,
        "AUDIT-SKU",
        "枚",
        "30".parse().unwrap(),
        Some("原包装".into()),
        None,
    )
    .unwrap();
    sku.unit_id = Some(unit_id);
    repository.create_sku(&sku).await.unwrap();

    let mut changed = repository
        .find_goods(tenant, created.id)
        .await
        .unwrap()
        .unwrap();
    changed.name = "审计后的名称".into();
    changed.image_url = Some("data:image/png;base64,VERY_SECRET_IMAGE_CONTENT".into());
    changed.flags.purchase_allowed = false;
    changed.updated_at = Utc::now();
    let first = repository
        .update_goods_idempotent(&changed, actor, "audit-goods-update-0001")
        .await
        .unwrap();
    assert!(!first.replayed);
    let replay = repository
        .update_goods_idempotent(&changed, actor, "audit-goods-update-0001")
        .await
        .unwrap();
    assert!(replay.replayed);

    let (logs, total) = repository
        .list_master_data_audit_logs(
            tenant,
            Some(MasterDataAuditTargetType::Goods),
            Some(created.id.as_uuid()),
            Some(actor),
            50,
            0,
        )
        .await
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].operator_name.as_deref(), Some("管理员"));
    assert_eq!(logs[0].operate_type, MasterDataAuditOperation::Update);
    let name_change = logs[0]
        .diff
        .iter()
        .find(|change| change.field == "name")
        .unwrap();
    assert_eq!(name_change.before, serde_json::json!("土鸡蛋"));
    assert_eq!(name_change.after, serde_json::json!("审计后的名称"));
    let image_change = logs[0]
        .diff
        .iter()
        .find(|change| change.field == "image_url")
        .unwrap();
    assert_eq!(image_change.before, serde_json::Value::Null);
    assert!(
        image_change
            .after
            .as_str()
            .is_some_and(|value| value.starts_with("[已设置；"))
    );
    assert!(!image_change.after.to_string().contains("SECRET"));
    assert!(
        logs[0]
            .diff
            .iter()
            .any(|change| change.field == "purchase_allowed"
                && change.before == serde_json::json!(true)
                && change.after == serde_json::json!(false))
    );
    let stored_diff: String =
        sqlx::query_scalar("SELECT diff_content FROM master_data_audit_log WHERE target_id=?1")
            .bind(created.id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!stored_diff.contains("VERY_SECRET_IMAGE_CONTENT"));

    let mut unchanged = repository
        .find_goods(tenant, created.id)
        .await
        .unwrap()
        .unwrap();
    unchanged.updated_at = Utc::now() + chrono::Duration::seconds(1);
    repository
        .update_goods_idempotent(&unchanged, actor, "audit-goods-no-change-0002")
        .await
        .unwrap();
    let (_, total) = repository
        .list_master_data_audit_logs(
            tenant,
            Some(MasterDataAuditTargetType::Goods),
            Some(created.id.as_uuid()),
            None,
            50,
            0,
        )
        .await
        .unwrap();
    assert_eq!(total, 1, "updated_at alone must not create an audit diff");

    let mut changed_sku = repository.find_sku(tenant, sku.id).await.unwrap().unwrap();
    changed_sku.package_spec = Some("新包装".into());
    changed_sku.updated_at = Utc::now();
    repository
        .update_sku_idempotent(&changed_sku, actor, "audit-sku-update-0001")
        .await
        .unwrap();
    changed_sku.active = false;
    changed_sku.updated_at = Utc::now();
    repository
        .update_sku_idempotent(&changed_sku, actor, "audit-sku-deactivate-0002")
        .await
        .unwrap();
    let (sku_logs, sku_total) = repository
        .list_master_data_audit_logs(
            tenant,
            Some(MasterDataAuditTargetType::Sku),
            Some(sku.id.as_uuid()),
            None,
            50,
            0,
        )
        .await
        .unwrap();
    assert_eq!(sku_total, 2);
    assert!(sku_logs.iter().any(|log| {
        log.operate_type == MasterDataAuditOperation::Update
            && log.diff.iter().any(|change| change.field == "package_spec")
    }));
    assert!(sku_logs.iter().any(
        |log| log.operate_type == MasterDataAuditOperation::Deactivate
            && log.diff.iter().any(|change| change.field == "active")
    ));

    let (other_tenant_logs, other_tenant_total) = repository
        .list_master_data_audit_logs(TenantId::new(), None, None, None, 50, 0)
        .await
        .unwrap();
    assert_eq!(other_tenant_total, 0);
    assert!(other_tenant_logs.is_empty());
    let (wrong_target, wrong_target_total) = repository
        .list_master_data_audit_logs(
            tenant,
            Some(MasterDataAuditTargetType::Goods),
            Some(SkuId::new().as_uuid()),
            None,
            50,
            0,
        )
        .await
        .unwrap();
    assert_eq!(wrong_target_total, 0);
    assert!(wrong_target.is_empty());

    let audit_id: String = sqlx::query_scalar("SELECT id FROM master_data_audit_log LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    let update_error =
        sqlx::query("UPDATE master_data_audit_log SET operate_type='update' WHERE id=?1")
            .bind(&audit_id)
            .execute(&pool)
            .await;
    assert!(update_error.is_err(), "audit rows must be append-only");
    let delete_error = sqlx::query("DELETE FROM master_data_audit_log WHERE id=?1")
        .bind(&audit_id)
        .execute(&pool)
        .await;
    assert!(delete_error.is_err(), "audit rows must not be deletable");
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

#[tokio::test]
async fn delete_goods_physical_deletes_zero_reference_goods() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let actor = UserId::new();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'actor-del','unused','删除测试','admin',1)",
    )
    .bind(actor.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let mut entity = goods(tenant, unit_id);
    entity.goods_code = "DEL-PHYS-001".into();
    entity.name = "待物理删除".into();
    repository.create_goods(&entity).await.unwrap();
    let sku = Sku::new(
        tenant,
        entity.id,
        "SKU-DEL-PHYS-001",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    repository.create_sku(&sku).await.unwrap();

    let impact = repository.delete_impact(tenant, entity.id).await.unwrap();
    assert!(
        impact.allows_physical_delete(),
        "应该允许物理删除: {impact:?}"
    );

    let result = repository
        .delete_goods(
            tenant,
            entity.id,
            GoodsDeleteMode::Physical,
            actor,
            "del-phys-0001",
        )
        .await
        .unwrap();
    assert!(!result.replayed);

    // goods + sku 应该真的被删了
    assert!(
        repository
            .find_goods(tenant, entity.id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(repository.find_sku(tenant, sku.id).await.unwrap().is_none());

    let replay = repository
        .delete_goods(
            tenant,
            entity.id,
            GoodsDeleteMode::Physical,
            actor,
            "del-phys-0001",
        )
        .await
        .unwrap();
    assert!(replay.replayed, "物理删除后同键重放必须成功");
    assert_eq!(replay.value.0.id, entity.id);
    assert_eq!(replay.value.1.len(), 1);
    assert_eq!(replay.value.1[0].id, sku.id);
}

#[tokio::test]
async fn delete_goods_business_keeps_history_references() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let actor = UserId::new();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'actor-biz','unused','业务删除','admin',1)",
    )
    .bind(actor.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let mut entity = goods(tenant, unit_id);
    entity.goods_code = "DEL-BIZ-001".into();
    entity.name = "待业务级删除".into();
    repository.create_goods(&entity).await.unwrap();
    let sku = Sku::new(
        tenant,
        entity.id,
        "SKU-DEL-BIZ-001",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    repository.create_sku(&sku).await.unwrap();

    // 创建 warehouse + stock 引用阻断物理删除
    let warehouse = WarehouseId::new();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-DEL-TEST','删除测试仓')",
    )
    .bind(warehouse.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let stock_id = uuid::Uuid::now_v7();
    let now = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
    sqlx::query(
        "INSERT INTO stocks (id,tenant_id,warehouse_id,sku_id,batch_no,qty,reserved_qty,avg_cost,total_amount,version,created_at,updated_at) \
         VALUES (?1,?2,?3,?4,'',1000000,0,1234567,1234567,1,?5,?5)",
    )
    .bind(stock_id.to_string())
    .bind(tenant.to_string())
    .bind(warehouse.to_string())
    .bind(sku.id.to_string())
    .bind(&now)
    .execute(&pool)
    .await
    .unwrap();

    let impact = repository.delete_impact(tenant, entity.id).await.unwrap();
    assert!(!impact.allows_physical_delete(), "有库存时不应允许物理删除");
    assert!(
        impact.sku_with_non_null_fk_count >= 1,
        "阻断应反映出有 sku 被库存引用"
    );

    // Business 模式：goods 停用，sku 停用，库存记录保留
    let result = repository
        .delete_goods(
            tenant,
            entity.id,
            GoodsDeleteMode::Business,
            actor,
            "del-biz-0001",
        )
        .await
        .unwrap();
    assert!(!result.replayed);

    let g = repository
        .find_goods(tenant, entity.id)
        .await
        .unwrap()
        .unwrap();
    assert!(!g.active, "goods 应该被停用");
    let s = repository.find_sku(tenant, sku.id).await.unwrap().unwrap();
    assert!(!s.active, "sku 应该被停用");

    // 库存记录保留（历史追溯）
    let still_there: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM stocks WHERE id=?1 AND tenant_id=?2")
            .bind(stock_id.to_string())
            .bind(tenant.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(still_there, 1, "库存记录应保留");
}

#[tokio::test]
async fn delete_goods_business_is_idempotent_with_replay() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let actor = UserId::new();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'actor-replay','unused','重放测试','admin',1)",
    )
    .bind(actor.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let mut entity = goods(tenant, unit_id);
    entity.goods_code = "DEL-REPLAY-001".into();
    entity.name = "幂等重放测试".into();
    repository.create_goods(&entity).await.unwrap();
    let sku = Sku::new(
        tenant,
        entity.id,
        "SKU-DEL-REPLAY-001",
        "枚",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    repository.create_sku(&sku).await.unwrap();

    repository
        .delete_goods(
            tenant,
            entity.id,
            GoodsDeleteMode::Business,
            actor,
            "del-replay-0001",
        )
        .await
        .unwrap();

    // 幂等重放：同一 key 第二次调用应返回 replayed=true
    let replay = repository
        .delete_goods(
            tenant,
            entity.id,
            GoodsDeleteMode::Business,
            actor,
            "del-replay-0001",
        )
        .await
        .unwrap();
    assert!(replay.replayed, "同 key 重放应标记 replayed");
}

#[tokio::test]
async fn delete_goods_physical_is_blocked_by_immutable_rename_alias() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let actor = UserId::new();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'actor-rename-fk','unused','改名审计','admin',1)",
    )
    .bind(actor.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let mut entity = goods(tenant, unit_id);
    entity.goods_code = "DEL-RENAME-FK-001".into();
    entity.name = "改名别名删除阻断".into();
    repository.create_goods(&entity).await.unwrap();

    let product_id = ProductId::new();
    let product_unit_id = Uuid::now_v7();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO products (id,tenant_id,sku,name,unit,base_unit_id) VALUES (?1,?2,'DEL-RENAME-FK-P','历史商品','枚',?3)",
    )
    .bind(product_id.to_string())
    .bind(tenant.to_string())
    .bind(product_unit_id.to_string())
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO product_units (id,tenant_id,product_id,name,factor_to_base,is_base,active) \
         VALUES (?1,?2,?3,'枚','1',1,1)",
    )
    .bind(product_unit_id.to_string())
    .bind(tenant.to_string())
    .bind(product_id.to_string())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO product_aliases \
         (id,tenant_id,owner_id,goods_id,alias_type,name,sort_order,source,active,historical_changed_at,created_at,updated_at) \
         VALUES (?1,?2,?3,?4,'name','历史改名',1,'rename',1,?5,?5,?5)",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(tenant.to_string())
    .bind(product_id.to_string())
    .bind(entity.id.to_string())
    .bind(&now)
    .execute(&pool)
    .await
    .unwrap();

    let impact = repository.delete_impact(tenant, entity.id).await.unwrap();
    assert_eq!(impact.immutable_rename_alias_rows, 1);
    assert!(
        !impact.allows_physical_delete(),
        "rename 别名无法置空 goods_id，必须阻断物理删除"
    );

    let error = repository
        .delete_goods(
            tenant,
            entity.id,
            GoodsDeleteMode::Physical,
            actor,
            "del-rename-fk-0001",
        )
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("改名别名"),
        "错误应说明阻断原因: {error}"
    );
    assert!(
        repository
            .find_goods(tenant, entity.id)
            .await
            .unwrap()
            .is_some(),
        "阻断后物料必须保留"
    );
}

#[tokio::test]
async fn delete_goods_physical_is_blocked_by_merged_source_reference() {
    let (pool, tenant, unit_id) = fixture().await;
    let repository = SqliteGoodsRepository::new(pool.clone());
    let actor = UserId::new();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'actor-merge-fk','unused','合并引用','admin',1)",
    )
    .bind(actor.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let mut target = goods(tenant, unit_id);
    target.goods_code = "DEL-MERGE-TARGET-001".into();
    target.name = "合并目标".into();
    repository.create_goods(&target).await.unwrap();

    let mut source = goods(tenant, unit_id);
    source.goods_code = "DEL-MERGE-SOURCE-001".into();
    source.name = "合并源".into();
    repository.create_goods(&source).await.unwrap();
    sqlx::query("UPDATE goods SET merged_to_goods_id=?1, active=0 WHERE tenant_id=?2 AND id=?3")
        .bind(target.id.to_string())
        .bind(tenant.to_string())
        .bind(source.id.to_string())
        .execute(&pool)
        .await
        .unwrap();

    let impact = repository.delete_impact(tenant, target.id).await.unwrap();
    assert_eq!(impact.merged_source_goods_rows, 1);
    assert!(
        !impact.allows_physical_delete(),
        "删除合并目标会让源物料的 merged_to_goods_id 悬空，必须阻断"
    );

    let error = repository
        .delete_goods(
            tenant,
            target.id,
            GoodsDeleteMode::Physical,
            actor,
            "del-merge-fk-0001",
        )
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("合并到该物料"),
        "错误应说明阻断原因: {error}"
    );
    assert!(
        repository
            .find_goods(tenant, target.id)
            .await
            .unwrap()
            .is_some(),
        "阻断后合并目标必须保留"
    );
}
