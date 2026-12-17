#![cfg(feature = "sqlite")]

use std::sync::Arc;

use chrono::Utc;
use jxc_application::{
    ActorContext, AppError, ChangeReservation, LedgerDirection, LedgerEntry, Migrator,
    ReserveStock, StockLedger, StockReservationRepository, StockReservationService,
};
use jxc_domain::*;
use jxc_infrastructure::{
    SqliteMigrator, SqliteStockLedger, SqliteStockReservationRepository,
    SqliteWarehouseScopeRepository,
};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn fixture() -> (sqlx::SqlitePool, TenantId, WarehouseId, SkuId) {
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
    let unit = UnitId::new();
    let goods = Goods::new(
        tenant,
        "G-RESERVE",
        "预占商品",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let warehouse = Warehouse::new(tenant, "W-RESERVE".into(), "预占仓".into(), None).unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-RESERVE",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'预占测试')")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO units (id,tenant_id,name) VALUES (?1,?2,'个')")
        .bind(unit.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) \
         VALUES (?1,?2,'G-RESERVE','预占商品',?3)",
    )
    .bind(goods.id.to_string())
    .bind(tenant.to_string())
    .bind(unit.to_string())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-RESERVE','预占仓')",
    )
    .bind(warehouse.id.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) \
         VALUES (?1,?2,?3,'SKU-RESERVE',?4,1000000)",
    )
    .bind(sku.id.to_string())
    .bind(tenant.to_string())
    .bind(goods.id.to_string())
    .bind(unit.to_string())
    .execute(&pool)
    .await
    .unwrap();
    (pool, tenant, warehouse.id, sku.id)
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
        reference_id: "receipt-1".into(),
        bill_id: None,
        bill_detail_id: None,
        source_line_key: "receipt-line-1".into(),
        request_key: "receipt-request-1".into(),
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
        source_id: "sales-order-1".into(),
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
async fn reservation_partial_release_consumption_replay_and_audit() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    let ledger = SqliteStockLedger::new(pool.clone());
    ledger.post(&receipt(tenant, warehouse, sku)).await.unwrap();
    let repository = SqliteStockReservationRepository::new(pool.clone());

    let reservation = repository
        .reserve(&reserve_command(
            tenant,
            warehouse,
            sku,
            60_000,
            "reserve-0001",
        ))
        .await
        .unwrap();
    assert_eq!(reservation.remaining, Qty4::from_raw(60_000));
    assert_eq!(reservation.status, ReservationStatus::Active);
    let replayed = repository
        .reserve(&reserve_command(
            tenant,
            warehouse,
            sku,
            60_000,
            "reserve-0001",
        ))
        .await
        .unwrap();
    assert_eq!(replayed.id, reservation.id);

    let (qty, reserved): (i64, i64) = sqlx::query_as("SELECT qty,reserved_qty FROM stocks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((qty, reserved), (100_000, 60_000));

    let insufficient = repository
        .reserve(&reserve_command(
            tenant,
            warehouse,
            sku,
            50_000,
            "reserve-0002",
        ))
        .await;
    assert!(insufficient.is_err(), "可用量只剩 4，不能再预占 5");

    let released = repository
        .release(&change(
            tenant,
            reservation.id,
            Some(20_000),
            "release-0001",
        ))
        .await
        .unwrap();
    assert_eq!(released.remaining, Qty4::from_raw(40_000));
    assert_eq!(released.status, ReservationStatus::Active);

    let consumed = repository
        .consume(&change(
            tenant,
            reservation.id,
            Some(30_000),
            "consume-0001",
        ))
        .await
        .unwrap();
    assert_eq!(consumed.remaining, Qty4::from_raw(10_000));
    assert_eq!(consumed.status, ReservationStatus::Active);
    let (qty, reserved): (i64, i64) = sqlx::query_as("SELECT qty,reserved_qty FROM stocks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((qty, reserved), (70_000, 10_000));

    let replayed = repository
        .consume(&change(
            tenant,
            reservation.id,
            Some(30_000),
            "consume-0001",
        ))
        .await
        .unwrap();
    assert_eq!(replayed.remaining, Qty4::from_raw(10_000));

    let consumed = repository
        .consume(&change(tenant, reservation.id, None, "consume-0002"))
        .await
        .unwrap();
    assert_eq!(consumed.remaining, Qty4::ZERO);
    assert_eq!(consumed.status, ReservationStatus::Consumed);

    // A replay must return the result of its own first request, not the latest
    // aggregate after the subsequent final consumption.
    let replay_after_close = repository
        .consume(&change(
            tenant,
            reservation.id,
            Some(30_000),
            "consume-0001",
        ))
        .await
        .unwrap();
    assert_eq!(replay_after_close.remaining, Qty4::from_raw(10_000));
    assert_eq!(replay_after_close.status, ReservationStatus::Active);

    let (qty, reserved, amount): (i64, i64, i64) =
        sqlx::query_as("SELECT qty,reserved_qty,total_amount FROM stocks")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((qty, reserved, amount), (60_000, 0, 150_000));

    let outflow: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_flows WHERE direction='out' AND movement_type='reservation_consumption'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(outflow, 2, "重放不得重复生成出库流水");
    let cost: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(amount),0) FROM stock_cost_flows WHERE direction='out'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(cost, 100_000, "4 个 × 2.5 = 10.0000");

    let events = repository
        .list_events(tenant, reservation.id)
        .await
        .unwrap();
    assert_eq!(events.len(), 4);
    assert_eq!(events[0].operation, "reserve");
    assert_eq!(events[1].operation, "release");
    assert_eq!(events[2].operation, "consume");
    assert_eq!(events[3].operation, "consume");

    assert!(
        repository
            .release(&change(tenant, reservation.id, None, "release-0002"))
            .await
            .is_err(),
        "已消耗关闭的预占不能再释放"
    );
    assert!(
        sqlx::query("UPDATE stock_reservation_events SET qty=1")
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM stock_reservation_events")
            .execute(&pool)
            .await
            .is_err()
    );

    let scopes = Arc::new(SqliteWarehouseScopeRepository::new(pool.clone()));
    let service = StockReservationService::new(Arc::new(repository), scopes);
    let forbidden = service
        .reserve(
            ActorContext {
                user_id: UserId::new(),
                tenant_id: tenant,
                role: Role::Sales,
            },
            reserve_command(tenant, warehouse, sku, 1, "reserve-0003"),
        )
        .await;
    assert!(matches!(forbidden, Err(AppError::Forbidden)));
}
