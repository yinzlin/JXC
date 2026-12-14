#![cfg(feature = "sqlite")]

use chrono::Utc;
use jxc_application::{
    MasterDataWritePort, Migrator, NamingWritePort, PriceStrategyWritePort,
    ProductBarcodeWritePort, ProductPartnerLinkWritePort, ScaleWritePort,
};
use jxc_domain::*;
use jxc_infrastructure::{
    SqliteCatalogWriter, SqliteGoodsRepository, SqliteMasterDataWriter, SqliteMigrator,
    SqlitePriceStrategyWriter, SqliteScaleStore,
};
use rust_decimal::Decimal;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn fixture() -> (sqlx::SqlitePool, TenantId, UserId, Product) {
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
    let actor = UserId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'统一审计')")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'audit-admin','unused','审计管理员','admin',1)",
    )
    .bind(actor.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let product = Product::new(
        tenant,
        "AUDIT-OLD-1".into(),
        "审计旧商品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    SqliteMasterDataWriter::new(pool.clone())
        .create_product(&product, actor, "audit-product-create-0001")
        .await
        .unwrap();
    (pool, tenant, actor, product)
}

#[tokio::test]
async fn legacy_master_data_writes_share_field_audit_and_replay_semantics() {
    let (pool, tenant, actor, product) = fixture().await;
    let writer = SqliteCatalogWriter::new(pool.clone());

    let alias = Alias::new(
        tenant,
        NameOwnerKind::Product,
        product.id.as_uuid(),
        "审计别名".into(),
    )
    .unwrap();
    writer
        .create_alias(&alias, actor, "audit-alias-create-0001")
        .await
        .unwrap();
    writer
        .create_alias(&alias, actor, "audit-alias-create-0001")
        .await
        .unwrap();
    let mut renamed = writer
        .create_alias(&alias, actor, "audit-alias-create-0001")
        .await
        .unwrap();
    let sort_order = renamed.sort_order;
    renamed
        .update("审计别名改".into(), true, sort_order)
        .unwrap();
    writer
        .update_alias(&renamed, actor, "audit-alias-update-0001")
        .await
        .unwrap();

    let barcode = ProductBarcode::new(
        tenant,
        product.id,
        BarcodeType::Ean13,
        "6901234567892".into(),
    )
    .unwrap();
    writer
        .create_barcode(&barcode, actor, "audit-barcode-create-0001")
        .await
        .unwrap();
    writer
        .delete_barcode(tenant, barcode.id, actor, "audit-barcode-delete-0001")
        .await
        .unwrap();

    let partner = Partner::new(
        tenant,
        PartnerKind::Supplier,
        "SUP-AUDIT-1".into(),
        "审计供应商".into(),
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
    let link = ProductPartnerLink::new(
        tenant,
        product.id,
        Some(partner.id),
        PartnerRole::Supplier,
        Some("供应商商品".into()),
        Some("SUP-AUDIT-CODE".into()),
    )
    .unwrap();
    writer
        .create(&link, actor, "audit-link-create-0001")
        .await
        .unwrap();
    writer
        .delete(tenant, link.id, actor, "audit-link-delete-0001")
        .await
        .unwrap();

    let strategy = PriceStrategy::new(
        tenant,
        PriceStrategyKind::Purchase,
        product.id,
        Some(partner.id),
        Some(PartnerRole::Supplier),
        Decimal::new(123400, 4),
        Utc::now(),
        None,
        Some("审计策略".into()),
    )
    .unwrap();
    let prices = SqlitePriceStrategyWriter::new(pool.clone());
    prices
        .create_strategy(&strategy, actor, "audit-price-create-0001")
        .await
        .unwrap();
    prices
        .delete_strategy(tenant, strategy.id, actor, "audit-price-delete-0001")
        .await
        .unwrap();

    let device = ScaleDevice::new(
        tenant,
        None,
        "AUDIT-SCALE".into(),
        "审计秤".into(),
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
    let scale = SqliteScaleStore::new(pool.clone());
    scale
        .create_device(&device, "audit-scale-device-0001")
        .await
        .unwrap();
    let code = ProductScaleCode::new(tenant, device.id, product.id, "00042".into()).unwrap();
    scale
        .create_product_scale_code(&code, actor, "audit-plu-create-0001")
        .await
        .unwrap();
    scale
        .delete_product_scale_code(tenant, code.id, actor, "audit-plu-delete-0001")
        .await
        .unwrap();

    let (product_logs, product_total) = SqliteGoodsRepository::new(pool.clone())
        .list_master_data_audit_logs(
            tenant,
            Some(MasterDataAuditTargetType::Product),
            Some(product.id.as_uuid()),
            Some(actor),
            50,
            0,
        )
        .await
        .unwrap();
    assert_eq!(product_total, 1);
    assert_eq!(
        product_logs[0].operate_type,
        MasterDataAuditOperation::Create
    );
    assert!(product_logs[0].diff.iter().any(|change| {
        change.field == "name" && change.after == serde_json::json!("审计旧商品")
    }));
    let image = product_logs[0]
        .diff
        .iter()
        .find(|change| change.field == "image_url")
        .unwrap();
    assert_eq!(image.after, serde_json::Value::Null);

    let alias_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM master_data_audit_log WHERE tenant_id=?1 AND target_type='product_alias' AND target_id=?2",
    )
    .bind(tenant.to_string())
    .bind(alias.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(alias_rows, 2, "创建幂等重放不得重复审计，修改应单独记录");

    for (target_type, target_id) in [
        ("product_barcode", barcode.id.as_uuid()),
        ("product_partner_link", link.id.as_uuid()),
        ("price_strategy", strategy.id.as_uuid()),
        ("product_scale_code", code.id.as_uuid()),
    ] {
        let operations: Vec<String> = sqlx::query_scalar(
            "SELECT operate_type FROM master_data_audit_log \
             WHERE tenant_id=?1 AND target_type=?2 AND target_id=?3 ORDER BY created_at,id",
        )
        .bind(tenant.to_string())
        .bind(target_type)
        .bind(target_id.to_string())
        .fetch_all(&pool)
        .await
        .unwrap();
        assert!(operations.contains(&"create".to_string()), "{target_type}");
        assert!(operations.contains(&"delete".to_string()), "{target_type}");
        let deletion: String = sqlx::query_scalar(
            "SELECT diff_content FROM master_data_audit_log \
             WHERE tenant_id=?1 AND target_type=?2 AND target_id=?3 AND operate_type='delete'",
        )
        .bind(tenant.to_string())
        .bind(target_type)
        .bind(target_id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(deletion.contains("\"after\":null"), "{target_type}");
    }

    let total: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM master_data_audit_log WHERE tenant_id=?1")
            .bind(tenant.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(total >= 10, "actual audit rows: {total}");
}

#[tokio::test]
async fn primary_barcode_switch_audits_retired_barcode_for_create_update_and_import() {
    let (pool, tenant, actor, product) = fixture().await;
    let writer = SqliteCatalogWriter::new(pool.clone());

    let mut first = ProductBarcode::new(
        tenant,
        product.id,
        BarcodeType::Supplier,
        "PRIMARY-OLD".into(),
    )
    .unwrap();
    first
        .update(BarcodeType::Supplier, first.code_value.clone(), true, true)
        .unwrap();
    writer
        .create_barcode(&first, actor, "audit-primary-create-0001")
        .await
        .unwrap();

    let mut second = ProductBarcode::new(
        tenant,
        product.id,
        BarcodeType::Supplier,
        "PRIMARY-NEW".into(),
    )
    .unwrap();
    second
        .update(BarcodeType::Supplier, second.code_value.clone(), true, true)
        .unwrap();
    writer
        .create_barcode(&second, actor, "audit-primary-create-0002")
        .await
        .unwrap();

    let first_diff: String = sqlx::query_scalar(
        "SELECT diff_content FROM master_data_audit_log \
         WHERE tenant_id=?1 AND target_type='product_barcode' AND target_id=?2 \
           AND idempotency_key='audit-primary-create-0002'",
    )
    .bind(tenant.to_string())
    .bind(first.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    let first_detail: serde_json::Value = serde_json::from_str(&first_diff).unwrap();
    let primary_change = first_detail["changes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|change| change["field"] == "is_primary")
        .unwrap();
    assert_eq!(primary_change["before"], serde_json::json!(true));
    assert_eq!(primary_change["after"], serde_json::json!(false));

    let mut first_updated = first.clone();
    first_updated
        .update(
            BarcodeType::Supplier,
            first_updated.code_value.clone(),
            true,
            true,
        )
        .unwrap();
    writer
        .update_barcode(&first_updated, actor, "audit-primary-update-0001")
        .await
        .unwrap();
    let second_update_diff: String = sqlx::query_scalar(
        "SELECT diff_content FROM master_data_audit_log \
         WHERE tenant_id=?1 AND target_type='product_barcode' AND target_id=?2 \
           AND idempotency_key='audit-primary-update-0001' AND operate_type='update'",
    )
    .bind(tenant.to_string())
    .bind(second.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(second_update_diff.contains("\"field\":\"is_primary\""));

    let mut imported = ProductBarcode::new(
        tenant,
        product.id,
        BarcodeType::Supplier,
        "PRIMARY-IMPORT".into(),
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
        writer
            .import_barcodes(
                tenant,
                std::slice::from_ref(&imported),
                actor,
                "audit-primary-import-0001",
            )
            .await
            .unwrap()
    );
    assert!(
        !writer
            .import_barcodes(
                tenant,
                std::slice::from_ref(&imported),
                actor,
                "audit-primary-import-0001",
            )
            .await
            .unwrap(),
        "同批幂等重放不得重复写审计"
    );

    let retired_by_import_diff: String = sqlx::query_scalar(
        "SELECT diff_content FROM master_data_audit_log \
         WHERE tenant_id=?1 AND target_type='product_barcode' AND target_id=?2 \
           AND idempotency_key='audit-primary-import-0001' AND operate_type='update'",
    )
    .bind(tenant.to_string())
    .bind(first.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(retired_by_import_diff.contains("\"field\":\"is_primary\""));
    let batch_audit_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM master_data_audit_log \
         WHERE tenant_id=?1 AND idempotency_key='audit-primary-import-0001'",
    )
    .bind(tenant.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        batch_audit_rows, 2,
        "同一导入键应同时记录新条码创建和旧主条码退主，重放不增加记录"
    );
}

#[tokio::test]
async fn goods_create_and_merge_audit_include_sku_ownership() {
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
    let actor = UserId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'合并审计')")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'merge-audit-admin','unused','合并审计管理员','admin',1)",
    )
    .bind(actor.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let repo = SqliteGoodsRepository::new(pool.clone());
    let unit = UnitId::new();
    sqlx::query("INSERT INTO units (id,tenant_id,code,name) VALUES (?1,?2,'PCS','件')")
        .bind(unit.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();

    let source = Goods::new(
        tenant,
        "AUDIT-SRC",
        "合并源",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let target = Goods::new(
        tenant,
        "AUDIT-DST",
        "合并目标",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    repo.create_goods_idempotent(&source, actor, "audit-source-create-0001")
        .await
        .unwrap();
    repo.create_goods_idempotent(&target, actor, "audit-target-create-0001")
        .await
        .unwrap();
    let mut sku = Sku::new(
        tenant,
        source.id,
        "AUDIT-MOVE-SKU",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    sku.unit_id = Some(unit);
    repo.create_sku_idempotent(&sku, actor, "audit-sku-create-0001")
        .await
        .unwrap();
    repo.merge_goods(
        tenant,
        source.id,
        target.id,
        actor,
        "audit-goods-merge-0001",
    )
    .await
    .unwrap();
    repo.merge_goods(
        tenant,
        source.id,
        target.id,
        actor,
        "audit-goods-merge-0001",
    )
    .await
    .unwrap();

    let (logs, total) = repo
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
    assert_eq!(total, 2, "create + merge; replay must not duplicate");
    let merge = logs
        .iter()
        .find(|log| log.operate_type == MasterDataAuditOperation::Merge)
        .unwrap();
    let goods_change = merge
        .diff
        .iter()
        .find(|change| change.field == "goods_id")
        .unwrap();
    assert_eq!(goods_change.before, serde_json::json!(source.id.as_uuid()));
    assert_eq!(goods_change.after, serde_json::json!(target.id.as_uuid()));

    let source_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM master_data_audit_log WHERE tenant_id=?1 AND target_type='goods' AND target_id=?2 AND operate_type='merge'",
    )
    .bind(tenant.to_string())
    .bind(source.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(source_rows, 1);
}
