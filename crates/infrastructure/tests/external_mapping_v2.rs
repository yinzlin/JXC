#![cfg(any(feature = "sqlite", feature = "postgres"))]

use jxc_domain::*;

async fn assert_repository_contract<R: ExternalMappingRepository>(
    repository: R,
    tenant: TenantId,
    other_tenant: TenantId,
    goods: GoodsId,
    sku: SkuId,
    partner: PartnerId,
    warehouse: WarehouseId,
) {
    let invalid = ExternalMapping::new(
        tenant,
        ExternalEntityType::Sku,
        "shop",
        "missing",
        uuid::Uuid::now_v7(),
        MappingMatchType::Manual,
        10_000,
    )
    .unwrap();
    assert!(
        repository
            .bind(&invalid, "mapping-missing-target")
            .await
            .is_err()
    );

    for (index, (entity_type, target_id)) in [
        (ExternalEntityType::Goods, goods.as_uuid()),
        (ExternalEntityType::Sku, sku.as_uuid()),
        (ExternalEntityType::Partner, partner.as_uuid()),
        (ExternalEntityType::Warehouse, warehouse.as_uuid()),
    ]
    .into_iter()
    .enumerate()
    {
        let mapping = ExternalMapping::new(
            tenant,
            entity_type,
            " ERP ",
            format!(" CODE-{index} "),
            target_id,
            MappingMatchType::Manual,
            10_000,
        )
        .unwrap();
        assert_eq!(mapping.source_system, "ERP");
        assert_eq!(mapping.source_code, format!("CODE-{index}"));
        let saved = repository
            .bind(&mapping, &format!("mapping-bind-{index}"))
            .await
            .unwrap();
        assert_eq!(saved.id, mapping.id);
        assert_eq!(saved.confidence_raw, 10_000);

        let replay = repository
            .bind(&mapping, &format!("mapping-bind-{index}"))
            .await
            .unwrap();
        assert_eq!(replay.id, saved.id);

        let by_source = repository
            .find_by_source(tenant, entity_type, "ERP", &format!("CODE-{index}"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(by_source.target_id, target_id);
        assert!(
            repository
                .find_by_source(other_tenant, entity_type, "ERP", &format!("CODE-{index}"))
                .await
                .unwrap()
                .is_none()
        );
    }

    let page = repository
        .list(
            tenant,
            ExternalMappingFilter {
                entity_type: Some(ExternalEntityType::Sku),
                source_system: Some("ERP".into()),
                target_id: Some(sku.as_uuid()),
                limit: 50,
                offset: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.items.len(), 1);

    let mut conflicting = ExternalMapping::new(
        tenant,
        ExternalEntityType::Sku,
        "ERP",
        "CODE-1",
        goods.as_uuid(),
        MappingMatchType::Manual,
        10_000,
    )
    .unwrap();
    let conflict = repository.bind(&conflicting, "mapping-bind-conflict").await;
    assert!(matches!(conflict, Err(DomainError::Conflict(_))));

    let other_tenant_target = ExternalMapping::new(
        tenant,
        ExternalEntityType::Warehouse,
        "ERP",
        "OTHER-TENANT",
        uuid::Uuid::now_v7(),
        MappingMatchType::Manual,
        10_000,
    )
    .unwrap();
    assert!(
        repository
            .bind(&other_tenant_target, "mapping-bind-other-tenant")
            .await
            .is_err()
    );

    let stored = page.items.into_iter().next().unwrap();
    repository
        .unbind(tenant, stored.id, "mapping-unbind-001")
        .await
        .unwrap();
    repository
        .unbind(tenant, stored.id, "mapping-unbind-001")
        .await
        .unwrap();
    assert!(repository.get(tenant, stored.id).await.unwrap().is_none());
    assert!(
        repository
            .unbind(tenant, stored.id, "mapping-unbind-002")
            .await
            .is_err()
    );

    conflicting.source_code = "CODE-0".into();
    assert!(
        repository
            .bind(&conflicting, "mapping-reused-key")
            .await
            .is_err(),
        "同一幂等键不能用于不同来源"
    );
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sqlite_external_mapping_roundtrip_and_constraints() {
    use jxc_application::Migrator;
    use jxc_infrastructure::{SqliteExternalMappingRepository, SqliteMigrator};
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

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
    let other_tenant = TenantId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'A'),(?2,'B')")
        .bind(tenant.to_string())
        .bind(other_tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();

    let goods = Goods::new(
        tenant,
        "G-MAP",
        "映射物料",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-MAP",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let partner = Partner::new(
        tenant,
        PartnerKind::Supplier,
        "SUP-MAP".to_string(),
        "映射供应商".to_string(),
        None,
        None,
    )
    .unwrap();
    let warehouse =
        Warehouse::new(tenant, "WH-MAP".to_string(), "映射仓库".to_string(), None).unwrap();
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name) VALUES (?1,?2,?3,?4)")
        .bind(goods.id.to_string())
        .bind(tenant.to_string())
        .bind(&goods.goods_code)
        .bind(&goods.name)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,conversion_rate) VALUES (?1,?2,?3,?4,1000000)")
        .bind(sku.id.to_string())
        .bind(tenant.to_string())
        .bind(goods.id.to_string())
        .bind(&sku.sku_code)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO partners (id,tenant_id,kind,is_supplier,is_customer,code,name) \
         VALUES (?1,?2,'supplier',1,0,?3,?4)",
    )
    .bind(partner.id.to_string())
    .bind(tenant.to_string())
    .bind(&partner.code)
    .bind(&partner.name)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,?3,?4)")
        .bind(warehouse.id.to_string())
        .bind(tenant.to_string())
        .bind(&warehouse.code)
        .bind(&warehouse.name)
        .execute(&pool)
        .await
        .unwrap();

    assert_repository_contract(
        SqliteExternalMappingRepository::new(pool),
        tenant,
        other_tenant,
        goods.id,
        sku.id,
        partner.id,
        warehouse.id,
    )
    .await;
}

#[cfg(feature = "postgres")]
#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_external_mapping_roundtrip_and_constraints() {
    use jxc_infrastructure::PgExternalMappingRepository;
    use sqlx::PgPool;

    let url = std::env::var("JXC_INFRA_TEST_DATABASE_URL").unwrap();
    let database = url
        .split_once("://")
        .and_then(|(_, rest)| rest.rsplit_once('/'))
        .map(|(_, database)| database.split(['?', '#']).next().unwrap_or(""))
        .unwrap_or_default();
    assert!(database.ends_with("_test"), "拒绝非测试数据库: {database}");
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

    let tenant = TenantId::new();
    let other_tenant = TenantId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'A'),($2,'B')")
        .bind(tenant.as_uuid())
        .bind(other_tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    let goods = Goods::new(
        tenant,
        "G-MAP",
        "映射物料",
        None,
        "件",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-MAP",
        "件",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    let partner = Partner::new(
        tenant,
        PartnerKind::Supplier,
        "SUP-MAP".to_string(),
        "映射供应商".to_string(),
        None,
        None,
    )
    .unwrap();
    let warehouse =
        Warehouse::new(tenant, "WH-MAP".to_string(), "映射仓库".to_string(), None).unwrap();
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name) VALUES ($1,$2,$3,$4)")
        .bind(goods.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(&goods.goods_code)
        .bind(&goods.name)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO skus (id,tenant_id,goods_id,sku_code,conversion_rate) VALUES ($1,$2,$3,$4,1)",
    )
    .bind(sku.id.as_uuid())
    .bind(tenant.as_uuid())
    .bind(goods.id.as_uuid())
    .bind(&sku.sku_code)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO partners (id,tenant_id,kind,is_supplier,is_customer,code,name) \
         VALUES ($1,$2,'supplier',TRUE,FALSE,$3,$4)",
    )
    .bind(partner.id.as_uuid())
    .bind(tenant.as_uuid())
    .bind(&partner.code)
    .bind(&partner.name)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,$3,$4)")
        .bind(warehouse.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(&warehouse.code)
        .bind(&warehouse.name)
        .execute(&pool)
        .await
        .unwrap();

    assert_repository_contract(
        PgExternalMappingRepository::new(pool.clone()),
        tenant,
        other_tenant,
        goods.id,
        sku.id,
        partner.id,
        warehouse.id,
    )
    .await;
    pool.close().await;
}
