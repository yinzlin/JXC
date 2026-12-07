#![cfg(feature = "postgres")]

mod support;

use jxc_application::{ExecuteStockBill, ExecuteStockBillLine, Migrator, StockBillRepository};
use jxc_domain::*;
use jxc_infrastructure::{PgMigrator, PgStockBillRepository};
use sqlx::PgPool;

async fn fixture() -> (PgPool, TenantId, WarehouseId, SkuId) {
    let (pool, tenant, source, _, _, sku) = fixture_warehouses().await;
    (pool, tenant, source, sku)
}

async fn fixture_warehouses() -> (
    PgPool,
    TenantId,
    WarehouseId,
    WarehouseId,
    WarehouseId,
    SkuId,
) {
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
    let unit = UnitId::new();
    let goods = Goods::new(
        tenant,
        "G-BILL-PG",
        "PG单据商品",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let warehouse = Warehouse::new(tenant, "W-BILL-PG".into(), "PG单据仓".into(), None).unwrap();
    let transit = Warehouse::new(tenant, "W-TRANSIT-PG".into(), "PG在途仓".into(), None).unwrap();
    let target = Warehouse::new(tenant, "W-TARGET-PG".into(), "PG目标仓".into(), None).unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-BILL-PG",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG单据测试')")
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
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES ($1,$2,'G-BILL-PG','PG单据商品',$3)")
        .bind(goods.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,'W-BILL-PG','PG单据仓')",
    )
    .bind(warehouse.id.as_uuid())
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,'W-TRANSIT-PG','PG在途仓'),($3,$2,'W-TARGET-PG','PG目标仓')")
        .bind(transit.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(target.id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES ($1,$2,$3,'SKU-BILL-PG',$4,1)")
        .bind(sku.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(goods.id.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    (pool, tenant, warehouse.id, transit.id, target.id, sku.id)
}

fn bill(tenant: TenantId, warehouse: WarehouseId, sku: SkuId, bill_no: &str) -> StockBill {
    bill_of_type(
        tenant,
        warehouse,
        sku,
        bill_no,
        StockBillType::PurchaseIn,
        None,
    )
}

fn transfer_bill(
    tenant: TenantId,
    source: WarehouseId,
    target: WarehouseId,
    sku: SkuId,
    bill_no: &str,
) -> StockBill {
    bill_of_type(
        tenant,
        source,
        sku,
        bill_no,
        StockBillType::Transfer,
        Some(target),
    )
}

fn bill_of_type(
    tenant: TenantId,
    warehouse: WarehouseId,
    sku: SkuId,
    bill_no: &str,
    bill_type: StockBillType,
    target: Option<WarehouseId>,
) -> StockBill {
    let detail = StockBillDetail::new(
        tenant,
        StockBillId::new(),
        1,
        sku,
        None,
        Qty4::from_raw(100_000),
        Some(Price6::from_raw(2_000_000)),
    )
    .unwrap();
    StockBill::new(
        tenant,
        bill_type,
        bill_no,
        Some(warehouse),
        target,
        vec![detail],
    )
    .unwrap()
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_purchase_bill_partial_execution_and_cost_snapshot() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    let repository = PgStockBillRepository::new(pool.clone());
    let mut bill = bill(tenant, warehouse, sku, "PI-PG-001");
    let detail_id = bill.details[0].id;
    repository
        .create(&bill, "pg-bill-create-0001")
        .await
        .unwrap();
    bill.transition(StockBillStatus::Submitted).unwrap();
    let submitted = repository
        .save_status(&bill, "pg-bill-submit-0001")
        .await
        .unwrap();
    assert_eq!(submitted.version, 1);
    bill.version = submitted.version;
    bill.transition(StockBillStatus::Approved).unwrap();
    let approved = repository
        .save_status(&bill, "pg-bill-approve-0001")
        .await
        .unwrap();
    assert_eq!(approved.version, 2);

    let first = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: bill.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(40_000),
                }],
                idempotency_key: "pg-execute-1".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(first.status, StockBillStatus::Executing);
    assert_eq!(first.details[0].cost_amount.unwrap().raw(), 80_000);
    let second = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: bill.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(60_000),
                }],
                idempotency_key: "pg-execute-2".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(second.status, StockBillStatus::Closed);
    assert_eq!(second.details[0].executed_quantity.raw(), 100_000);
    assert_eq!(second.details[0].cost_amount.unwrap().raw(), 200_000);

    let replay = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: bill.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(60_000),
                }],
                idempotency_key: "pg-execute-2".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(replay.status, StockBillStatus::Closed);
    let flow_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(flow_count, 2);
    let execution_cost: rust_decimal::Decimal = sqlx::query_scalar(
        "SELECT cost_amount FROM stock_bill_executions WHERE idempotency_key='pg-execute-1'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(Money4::from_decimal(execution_cost).unwrap().raw(), 80_000);
    let stock_qty: rust_decimal::Decimal = sqlx::query_scalar("SELECT qty FROM stocks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(Qty4::from_decimal(stock_qty).unwrap().raw(), 100_000);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_concurrent_create_status_and_execute_are_idempotent() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    let create_payload = bill(tenant, warehouse, sku, "PI-PG-CONCURRENT");

    let create_results = futures_util::future::join_all((0..6).map(|_| {
        let repository = PgStockBillRepository::new(pool.clone());
        let payload = create_payload.clone();
        async move {
            repository
                .create(&payload, "pg-concurrent-create-0001")
                .await
        }
    }))
    .await;
    for result in create_results {
        assert_eq!(result.unwrap().id, create_payload.id);
    }
    let bill_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_bills")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(bill_count, 1);

    let mut submitted = create_payload.clone();
    submitted.transition(StockBillStatus::Submitted).unwrap();
    let status_results = futures_util::future::join_all((0..6).map(|_| {
        let repository = PgStockBillRepository::new(pool.clone());
        let payload = submitted.clone();
        async move {
            repository
                .save_status(&payload, "pg-concurrent-submit-0001")
                .await
        }
    }))
    .await;
    for result in status_results {
        assert_eq!(result.unwrap().version, 1);
    }

    submitted.version = 1;
    submitted.transition(StockBillStatus::Approved).unwrap();
    let approved = PgStockBillRepository::new(pool.clone())
        .save_status(&submitted, "pg-concurrent-approve-0001")
        .await
        .unwrap();
    assert_eq!(approved.version, 2);

    let command = ExecuteStockBill {
        bill_id: approved.id,
        lines: vec![ExecuteStockBillLine {
            detail_id: approved.details[0].id,
            quantity: Qty4::from_raw(40_000),
        }],
        idempotency_key: "pg-concurrent-execute-0001".into(),
        release_expired: false,
    };
    let execution_results = futures_util::future::join_all((0..6).map(|_| {
        let repository = PgStockBillRepository::new(pool.clone());
        let command = command.clone();
        async move { repository.execute(tenant, command).await }
    }))
    .await;
    for result in execution_results {
        let executed = result.unwrap();
        assert_eq!(executed.status, StockBillStatus::Executing);
        assert_eq!(executed.details[0].executed_quantity.raw(), 40_000);
    }
    let flow_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(flow_count, 1);
    let execution_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_bill_executions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(execution_count, 1);

    let current = PgStockBillRepository::new(pool.clone())
        .find(tenant, approved.id)
        .await
        .unwrap()
        .unwrap();
    let remaining = current.details[0].remaining_quantity().unwrap();
    let detail_id = current.details[0].id;
    let bill_id = current.id;
    let competing = futures_util::future::join_all((0..2).map(|index| {
        let repository = PgStockBillRepository::new(pool.clone());
        let command = ExecuteStockBill {
            bill_id,
            lines: vec![ExecuteStockBillLine {
                detail_id,
                quantity: remaining,
            }],
            idempotency_key: format!("pg-concurrent-compete-000{index}"),
            release_expired: false,
        };
        async move { repository.execute(tenant, command).await }
    }))
    .await;
    let successes = competing.iter().filter(|result| result.is_ok()).count();
    let failures: Vec<_> = competing
        .iter()
        .filter_map(|result| result.as_ref().err())
        .collect();
    assert_eq!(successes, 1, "竞争结果: {failures:?}");
    let flow_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(flow_count, 2);
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_in_transit_transfer_ships_receives_and_writes_off_shortage() {
    use jxc_application::ReceiveTransitBill;

    let (pool, tenant, source, transit, target, sku) = fixture_warehouses().await;
    let repository = PgStockBillRepository::new(pool.clone());

    // Fund the source through a regular purchase bill.
    let mut incoming = bill(tenant, source, sku, "PI-TRANSIT-FUND");
    repository
        .create(&incoming, "pg-transit-fund-create")
        .await
        .unwrap();
    incoming.transition(StockBillStatus::Submitted).unwrap();
    let saved = repository
        .save_status(&incoming, "pg-transit-fund-submit")
        .await
        .unwrap();
    incoming.version = saved.version;
    incoming.transition(StockBillStatus::Approved).unwrap();
    let saved = repository
        .save_status(&incoming, "pg-transit-fund-approve")
        .await
        .unwrap();
    repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: incoming.id,
                lines: vec![],
                idempotency_key: "pg-transit-fund-execute".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(saved.status, StockBillStatus::Approved);

    let mut transfer = transfer_bill(tenant, source, target, sku, "TR-PG-001");
    transfer.transit_warehouse_id = Some(transit);
    let detail_id = transfer.details[0].id;
    repository
        .create(&transfer, "pg-transit-create")
        .await
        .unwrap();
    transfer.transition(StockBillStatus::Submitted).unwrap();
    let saved = repository
        .save_status(&transfer, "pg-transit-submit")
        .await
        .unwrap();
    transfer.version = saved.version;
    transfer.transition(StockBillStatus::Approved).unwrap();
    let saved = repository
        .save_status(&transfer, "pg-transit-approve")
        .await
        .unwrap();
    transfer.version = saved.version;

    let shipped = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: transfer.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(60_000),
                }],
                idempotency_key: "pg-transit-ship".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(shipped.status, StockBillStatus::Executing);

    let received = repository
        .receive_transit(
            tenant,
            ReceiveTransitBill {
                bill_id: transfer.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(50_000),
                }],
                shortage: true,
                idempotency_key: "pg-transit-receive".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(received.status, StockBillStatus::Closed);

    let qty = |warehouse: WarehouseId| {
        let pool = pool.clone();
        async move {
            let raw: rust_decimal::Decimal = sqlx::query_scalar(
                "SELECT COALESCE((SELECT qty FROM stocks WHERE tenant_id=$1 AND warehouse_id=$2 AND sku_id=$3),0)",
            )
            .bind(tenant.as_uuid())
            .bind(warehouse.as_uuid())
            .bind(sku.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
            Qty4::from_decimal(raw).unwrap().raw()
        }
    };
    assert_eq!(qty(source).await, 40_000, "入库 10 件，发出 6 件");
    assert_eq!(qty(transit).await, 0, "一件在途差额已核销");
    assert_eq!(qty(target).await, 50_000);
    let shortage_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_flows WHERE movement_type='transfer_shortage'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(shortage_count, 1);
}
