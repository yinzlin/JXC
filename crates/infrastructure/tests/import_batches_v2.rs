#![cfg(feature = "sqlite")]

use chrono::Utc;
use jxc_application::Migrator;
use jxc_domain::*;
use jxc_infrastructure::{SqliteImportRepository, SqliteMigrator};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn fixture() -> (sqlx::SqlitePool, TenantId, WarehouseId, SkuId, UserId) {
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
    let unit = UnitId::new();
    let goods = Goods::new(
        tenant,
        "G-IMP",
        "导入测试商品",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let warehouse = Warehouse::new(tenant, "W-IMP".into(), "导入仓".into(), None).unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-IMP",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let now = Utc::now().to_rfc3339();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'导入测试')")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,created_at,updated_at) VALUES (?1,?2,'imp-admin','x','管理员','admin',?3,?3)")
        .bind(user.to_string())
        .bind(tenant.to_string())
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,name) VALUES (?1,?2,'个')")
        .bind(unit.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES (?1,?2,'G-IMP','导入测试商品',?3)")
        .bind(goods.id.to_string())
        .bind(tenant.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-IMP','导入仓')")
        .bind(warehouse.id.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES (?1,?2,?3,'SKU-IMP',?4,1000000)")
        .bind(sku.id.to_string())
        .bind(tenant.to_string())
        .bind(goods.id.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO sku_units (id,tenant_id,sku_id,name,factor_to_base,is_base,active,created_at,updated_at) VALUES (?1,?2,?3,'个',1000000,1,1,?4,?4)")
        .bind(uuid::Uuid::now_v7().to_string())
        .bind(tenant.to_string())
        .bind(sku.id.to_string())
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
    (pool, tenant, warehouse.id, sku.id, user)
}

#[tokio::test]
async fn import_repository_stages_matches_reserves_and_rolls_back() {
    let (pool, tenant, _warehouse, sku, user) = fixture().await;
    let repo = SqliteImportRepository::new(pool.clone());
    let now = Utc::now();
    let batch = ImportBatch::new(tenant, "erp".into(), "master_data", user, now).unwrap();
    repo.create_batch(&batch).await.unwrap();

    let rows = vec![
        ImportStagingRow::new(
            tenant,
            batch.id,
            1,
            json!({"source_doc_no":"DOC-1","source_code":"SKU-IMP","name":"导入测试商品","unit":"个"}),
        )
        .unwrap(),
        ImportStagingRow::new(
            tenant,
            batch.id,
            2,
            json!({"source_code":"UNKNOWN","name":"未知商品","unit":"箱"}),
        )
        .unwrap(),
    ];
    repo.append_rows(&rows).await.unwrap();
    assert_eq!(
        repo.list_rows(tenant, batch.id, None).await.unwrap().len(),
        2
    );

    let first = repo
        .reserve_source_document(tenant, batch.id, "erp", "DOC-1")
        .await
        .unwrap();
    assert!(matches!(first, ImportDocumentReservation::Created(_)));
    let replayed = repo
        .reserve_source_document(tenant, batch.id, "erp", "DOC-1")
        .await
        .unwrap();
    assert!(matches!(replayed, ImportDocumentReservation::Replayed(_)));

    sqlx::query("UPDATE import_source_document SET status='imported' WHERE tenant_id=?1 AND source_doc_no='DOC-1'")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let conflict = repo
        .reserve_source_document(tenant, batch.id, "erp", "DOC-1")
        .await
        .unwrap();
    assert!(matches!(
        conflict,
        ImportDocumentReservation::ImportedConflict(_)
    ));

    let candidates = repo
        .find_candidates(
            tenant,
            &ImportCandidateQuery {
                entity_type: ExternalEntityType::Sku,
                name: "导入测试商品".into(),
                spec: "SKU-IMP".into(),
                unit_name: "个".into(),
                category_hint: None,
                limit: 10,
            },
        )
        .await
        .unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].target_id, sku.as_uuid());
    assert_eq!(
        repo.unit_factor(tenant, sku, "个").await.unwrap(),
        Some(Rate6::from_raw(1_000_000))
    );
    assert!(
        repo.validate_target(tenant, ExternalEntityType::Sku, sku.as_uuid())
            .await
            .unwrap()
    );

    let matched = rows[0]
        .decide(
            ImportRowStatus::Matched,
            Some(sku),
            None,
            None,
            Some(10_000),
            None,
        )
        .unwrap();
    repo.update_row(&matched).await.unwrap();
    assert_eq!(
        repo.list_rows(tenant, batch.id, Some(ImportRowStatus::Matched))
            .await
            .unwrap()
            .len(),
        1
    );

    let changed = repo
        .rollback(
            tenant,
            batch.id,
            ImportSourceDocumentStatus::Reversed,
            Utc::now(),
        )
        .await
        .unwrap();
    assert_eq!(changed, 1);
    assert_eq!(
        repo.get_batch(tenant, batch.id)
            .await
            .unwrap()
            .unwrap()
            .status,
        ImportBatchStatus::RolledBack
    );
    assert!(
        repo.list_rows(tenant, batch.id, None)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        repo.source_document_status(tenant, "erp", "DOC-1")
            .await
            .unwrap(),
        Some(ImportSourceDocumentStatus::Reversed)
    );
}
