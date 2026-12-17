#![cfg(feature = "postgres")]

mod support;

use chrono::Utc;
use jxc_application::Migrator;
use jxc_domain::*;
use jxc_infrastructure::{PgImportRepository, PgMigrator};
use serde_json::json;
use sqlx::PgPool;

async fn fixture() -> (PgPool, TenantId, WarehouseId, SkuId, UserId) {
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
    let user = UserId::new();
    let unit = UnitId::new();
    let goods = Goods::new(
        tenant,
        "G-IMP-PG",
        "导入测试商品PG",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let warehouse = Warehouse::new(tenant, "W-IMP-PG".into(), "导入仓PG".into(), None).unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-IMP-PG",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();

    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'导入测试PG')")
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO users (id,tenant_id,username,password_hash,display_name,role) VALUES ($1,$2,'imp-admin-pg','x','管理员','admin')")
        .bind(user.as_uuid())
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
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES ($1,$2,'G-IMP-PG','导入测试商品PG',$3)")
        .bind(goods.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,'W-IMP-PG','导入仓PG')",
    )
    .bind(warehouse.id.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES ($1,$2,$3,'SKU-IMP-PG',$4,1000000)")
        .bind(sku.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(goods.id.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO sku_units (id,tenant_id,sku_id,name,factor_to_base,is_base,active,created_at,updated_at) VALUES ($1,$2,$3,'个',1,TRUE,TRUE,now(),now())")
        .bind(uuid::Uuid::now_v7())
        .bind(tenant.as_uuid())
        .bind(sku.id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    (pool, tenant, warehouse.id, sku.id, user)
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_import_repository_stages_matches_reserves_and_rolls_back() {
    let (pool, tenant, _warehouse, sku, user) = fixture().await;
    let repo = PgImportRepository::new(pool.clone());
    let now = Utc::now();
    let batch = ImportBatch::new(tenant, "erp".into(), "master_data", user, now).unwrap();
    repo.create_batch(&batch).await.unwrap();

    let rows = vec![
        ImportStagingRow::new(
            tenant,
            batch.id,
            1,
            json!({"source_doc_no":"DOC-1","source_code":"SKU-IMP-PG","name":"导入测试商品PG","unit":"个"}),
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

    sqlx::query("UPDATE import_source_document SET status='imported' WHERE tenant_id=$1 AND source_doc_no='DOC-1'")
        .bind(tenant.as_uuid())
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
                name: "导入测试商品PG".into(),
                spec: "SKU-IMP-PG".into(),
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
