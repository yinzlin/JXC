#![cfg(feature = "postgres")]

mod support;

use chrono::Utc;
use jxc_application::{
    ChangeReservation, LedgerDirection, LedgerEntry, Migrator, ReserveStock, StockLedger,
    StockReservationRepository,
};
use jxc_domain::*;
use jxc_infrastructure::{PgMigrator, PgStockLedger, PgStockReservationRepository};
use sqlx::PgPool;

async fn fixture(pool: &PgPool) -> (TenantId, WarehouseId, SkuId) {
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(pool)
        .await
        .unwrap();
    PgMigrator(pool.clone()).migrate().await.unwrap();

    let tenant = TenantId::new();
    let unit = UnitId::new();
    let goods = Goods::new(
        tenant,
        "G-RESERVE-PG",
        "PG预占商品",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let warehouse = Warehouse::new(tenant, "W-RESERVE-PG".into(), "PG预占仓".into(), None).unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-RESERVE-PG",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG预占测试')")
        .bind(tenant.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,name) VALUES ($1,$2,'个')")
        .bind(unit.as_uuid())
        .bind(tenant.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES ($1,$2,'G-RESERVE-PG','PG预占商品',$3)")
        .bind(goods.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(unit.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,'W-RESERVE-PG','PG预占仓')",
    )
    .bind(warehouse.id.as_uuid())
    .bind(tenant.as_uuid())
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES ($1,$2,$3,'SKU-RESERVE-PG',$4,1)")
        .bind(sku.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(goods.id.as_uuid())
        .bind(unit.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    (tenant, warehouse.id, sku.id)
}

fn receipt(tenant: TenantId, warehouse: WarehouseId, sku: SkuId) -> LedgerEntry {
    LedgerEntry {
        tenant_id: tenant,
        warehouse_id: warehouse,
        sku_id: sku,
        batch_no: String::new(),
        expire_date: None,
        direction: LedgerDirection::In,
        movement_type: "purchase_receipt".into(),
        quantity: Qty4::from_raw(100_000),
        unit_cost: Price6::from_raw(2_500_000),
        cost_override: None,
        cost_layer_id: None,
        allow_negative_stock: false,
        expired_release: false,
        released_reserved_quantity: Qty4::ZERO,
        reference_type: "test_receipt".into(),
        reference_id: "receipt-pg-1".into(),
        bill_id: None,
        bill_detail_id: None,
        source_line_key: "receipt-pg-line-1".into(),
        request_key: "receipt-pg-request-1".into(),
        occurred_at: Utc::now(),
    }
}

fn reserve_command(
    tenant: TenantId,
    warehouse: WarehouseId,
    sku: SkuId,
    quantity: i64,
    key: &str,
) -> ReserveStock {
    ReserveStock {
        tenant_id: tenant,
        warehouse_id: warehouse,
        sku_id: sku,
        batch_no: String::new(),
        quantity: Qty4::from_raw(quantity),
        source_type: "sales_order".into(),
        source_id: "sales-order-pg-1".into(),
        request_key: key.into(),
        occurred_at: Utc::now(),
    }
}

fn change(
    tenant: TenantId,
    id: StockReservationId,
    quantity: Option<i64>,
    key: &str,
) -> ChangeReservation {
    ChangeReservation {
        tenant_id: tenant,
        reservation_id: id,
        quantity: quantity.map(Qty4::from_raw),
        request_key: key.into(),
        occurred_at: Utc::now(),
    }
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_reservation_partial_lifecycle_matches_sqlite() {
    let url = support::postgres_test_database_url("JXC_INFRA_TEST_DATABASE_URL");
    let pool = PgPool::connect(&url).await.unwrap();
    let (tenant, warehouse, sku) = fixture(&pool).await;
    PgStockLedger::new(pool.clone())
        .post(&receipt(tenant, warehouse, sku))
        .await
        .unwrap();
    let repository = PgStockReservationRepository::new(pool.clone());

    let reservation = repository
        .reserve(&reserve_command(
            tenant,
            warehouse,
            sku,
            60_000,
            "pg-reserve-0001",
        ))
        .await
        .unwrap();
    let replayed = repository
        .reserve(&reserve_command(
            tenant,
            warehouse,
            sku,
            60_000,
            "pg-reserve-0001",
        ))
        .await
        .unwrap();
    assert_eq!(replayed.id, reservation.id);

    assert!(
        repository
            .reserve(&reserve_command(
                tenant,
                warehouse,
                sku,
                50_000,
                "pg-reserve-0002"
            ))
            .await
            .is_err()
    );
    repository
        .release(&change(
            tenant,
            reservation.id,
            Some(20_000),
            "pg-release-0001",
        ))
        .await
        .unwrap();
    let first = repository
        .consume(&change(
            tenant,
            reservation.id,
            Some(30_000),
            "pg-consume-0001",
        ))
        .await
        .unwrap();
    assert_eq!(first.remaining, Qty4::from_raw(10_000));
    let replay = repository
        .consume(&change(
            tenant,
            reservation.id,
            Some(30_000),
            "pg-consume-0001",
        ))
        .await
        .unwrap();
    assert_eq!(replay.remaining, Qty4::from_raw(10_000));
    let last = repository
        .consume(&change(tenant, reservation.id, None, "pg-consume-0002"))
        .await
        .unwrap();
    assert_eq!(last.status, ReservationStatus::Consumed);
    let replay_after_close = repository
        .consume(&change(
            tenant,
            reservation.id,
            Some(30_000),
            "pg-consume-0001",
        ))
        .await
        .unwrap();
    assert_eq!(replay_after_close.remaining, Qty4::from_raw(10_000));
    assert_eq!(replay_after_close.status, ReservationStatus::Active);

    let qty: rust_decimal::Decimal = sqlx::query_scalar("SELECT qty FROM stocks")
        .fetch_one(&pool)
        .await
        .unwrap();
    let reserved: rust_decimal::Decimal = sqlx::query_scalar("SELECT reserved_qty FROM stocks")
        .fetch_one(&pool)
        .await
        .unwrap();
    let amount: rust_decimal::Decimal = sqlx::query_scalar("SELECT total_amount FROM stocks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(Qty4::from_decimal(qty).unwrap().raw(), 60_000);
    assert_eq!(Qty4::from_decimal(reserved).unwrap().raw(), 0);
    assert_eq!(Money4::from_decimal(amount).unwrap().raw(), 150_000);

    let outflow: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_flows WHERE direction='out' AND movement_type='reservation_consumption'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(outflow, 2);
    let events = repository
        .list_events(tenant, reservation.id)
        .await
        .unwrap();
    assert_eq!(events.len(), 4);
    assert!(
        sqlx::query("UPDATE stock_reservation_events SET qty=1")
            .execute(&pool)
            .await
            .is_err()
    );
}
