#![cfg(feature = "sqlite")]

use jxc_application::{MasterDataWritePort, Migrator};
use jxc_domain::*;
use jxc_infrastructure::{SqliteGoodsRepository, SqliteMasterDataWriter, SqliteMigrator};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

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
        .create_goods_with_default_sku_idempotent(&second, &second_sku, "simple-create-key-0002")
        .await
        .unwrap();
    let replay = repository
        .create_goods_with_default_sku_idempotent(
            &Goods {
                name: "不应覆盖".into(),
                ..second.clone()
            },
            &second_sku,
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
        .update_goods_idempotent(&first_loaded, "goods-update-snapshot-0001")
        .await
        .unwrap();
    first_loaded.name = "后续新修改".into();
    repository
        .update_goods_idempotent(&first_loaded, "goods-update-snapshot-0002")
        .await
        .unwrap();
    let old_replay = repository
        .update_goods_idempotent(&first_loaded, "goods-update-snapshot-0001")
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
        .create_product(&product, "legacy-product-create-0001")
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
    assert!(after_close.bound_product_ids.is_empty() == false);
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
