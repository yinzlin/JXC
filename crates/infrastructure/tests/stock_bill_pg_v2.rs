#![cfg(feature = "postgres")]

mod support;

use chrono::Utc;
use jxc_application::{
    ExecuteStockBill, ExecuteStockBillLine, LedgerDirection, LedgerEntry, Migrator,
    StockBillRepository, StockLedger, StockLedgerQueryRepository,
};
use jxc_domain::*;
use jxc_infrastructure::{
    PgMigrator, PgStockBillRepository, PgStockLedger, PgStockQueryRepository,
};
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
                    cost_layer_id: None,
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
                    cost_layer_id: None,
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
                    cost_layer_id: None,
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
            cost_layer_id: None,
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
                cost_layer_id: None,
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

    let early = repository
        .receive_transit(
            tenant,
            ReceiveTransitBill {
                bill_id: transfer.id,
                lines: vec![],
                shortage: false,
                idempotency_key: "pg-transit-before-ship".into(),
                release_expired: false,
            },
        )
        .await;
    assert!(early.is_err(), "未发货不能确认到货或空单关闭");

    let shipped = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: transfer.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(60_000),
                    cost_layer_id: None,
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
                    cost_layer_id: None,
                }],
                shortage: true,
                idempotency_key: "pg-transit-receive".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(received.status, StockBillStatus::Closed);

    let replay = repository
        .receive_transit(
            tenant,
            ReceiveTransitBill {
                bill_id: transfer.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(50_000),
                    cost_layer_id: None,
                }],
                shortage: true,
                idempotency_key: "pg-transit-receive".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(replay.version, received.version, "关闭后仍可重放最终到货键");

    let new_key = repository
        .receive_transit(
            tenant,
            ReceiveTransitBill {
                bill_id: transfer.id,
                lines: vec![],
                shortage: true,
                idempotency_key: "pg-transit-after-close-new-key".into(),
                release_expired: false,
            },
        )
        .await;
    assert!(new_key.is_err(), "关闭后新键不得继续核销");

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

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_count_freeze_void_and_expired_release_follow_the_same_boundaries() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    let repository = PgStockBillRepository::new(pool.clone());
    let batch = "PG-FROZEN-EXP";

    let mut incoming = bill(tenant, warehouse, sku, "PI-PG-FREEZE-FUND");
    incoming.details[0].quantity = Qty4::from_raw(50_000);
    incoming.details[0].batch_no = batch.into();
    incoming.details[0].expire_date =
        Some(chrono::Utc::now().date_naive() + chrono::Duration::days(30));
    repository
        .create(&incoming, "pg-freeze-fund-create")
        .await
        .unwrap();
    incoming.transition(StockBillStatus::Submitted).unwrap();
    let saved = repository
        .save_status(&incoming, "pg-freeze-fund-submit")
        .await
        .unwrap();
    incoming.version = saved.version;
    incoming.transition(StockBillStatus::Approved).unwrap();
    let saved = repository
        .save_status(&incoming, "pg-freeze-fund-approve")
        .await
        .unwrap();
    incoming.version = saved.version;
    repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: incoming.id,
                lines: vec![],
                idempotency_key: "pg-freeze-fund-execute".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();

    let mut sale = bill_of_type(
        tenant,
        warehouse,
        sku,
        "SO-PG-FROZEN",
        StockBillType::SaleOut,
        None,
    );
    sale.details[0].quantity = Qty4::from_raw(10_000);
    sale.details[0].batch_no = batch.into();
    let sale_detail = sale.details[0].id;
    repository
        .create(&sale, "pg-freeze-sale-create")
        .await
        .unwrap();
    sale.transition(StockBillStatus::Submitted).unwrap();
    let saved = repository
        .save_status(&sale, "pg-freeze-sale-submit")
        .await
        .unwrap();
    sale.version = saved.version;
    sale.transition(StockBillStatus::Approved).unwrap();
    let saved = repository
        .save_status(&sale, "pg-freeze-sale-approve")
        .await
        .unwrap();
    sale.version = saved.version;

    let mut count = bill_of_type(
        tenant,
        warehouse,
        sku,
        "CK-PG-FROZEN",
        StockBillType::Check,
        None,
    );
    count.details[0].batch_no = batch.into();
    repository
        .create(&count, "pg-freeze-count-create")
        .await
        .unwrap();
    count.transition(StockBillStatus::Submitted).unwrap();
    let saved = repository
        .save_status(&count, "pg-freeze-count-submit")
        .await
        .unwrap();
    count.version = saved.version;

    let blocked = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: sale.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id: sale_detail,
                    quantity: Qty4::from_raw(10_000),
                    cost_layer_id: None,
                }],
                idempotency_key: "pg-freeze-sale-blocked".into(),
                release_expired: true,
            },
        )
        .await;
    assert!(blocked.is_err(), "提交后的盘点应冻结同仓库/SKU/批次");

    count.transition(StockBillStatus::Void).unwrap();
    let saved = repository
        .save_status(&count, "pg-freeze-count-void")
        .await
        .unwrap();
    assert_eq!(saved.status, StockBillStatus::Void);

    // Age the stock row directly to simulate time passing; inbound validation
    // intentionally rejects already-past expiry dates on both engines.
    sqlx::query("UPDATE stocks SET expire_date='2020-01-01' WHERE tenant_id=$1 AND sku_id=$2")
        .bind(tenant.as_uuid())
        .bind(sku.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    let expired = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: sale.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id: sale_detail,
                    quantity: Qty4::from_raw(10_000),
                    cost_layer_id: None,
                }],
                idempotency_key: "pg-freeze-sale-expired".into(),
                release_expired: false,
            },
        )
        .await;
    assert!(expired.is_err(), "作废解冻后仍须拦截过期批次");

    let released = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: sale.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id: sale_detail,
                    quantity: Qty4::from_raw(10_000),
                    cost_layer_id: None,
                }],
                idempotency_key: "pg-freeze-sale-released".into(),
                release_expired: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(released.status, StockBillStatus::Closed);

    use jxc_application::StockLedgerQueryRepository;
    use jxc_infrastructure::PgStockQueryRepository;
    let query = PgStockQueryRepository::new(pool.clone());
    let readable = std::collections::BTreeSet::from([warehouse]);
    let expiring = query
        .list_expiring(tenant, Some(&readable), 30, 100, 0)
        .await
        .unwrap();
    assert_eq!(expiring.len(), 1);
    assert_eq!(expiring[0].batch_no, batch);
    assert_eq!(expiring[0].quantity, "4.0000");
    let no_access = std::collections::BTreeSet::from([WarehouseId::new()]);
    let hidden = query
        .list_expiring(tenant, Some(&no_access), 30, 100, 0)
        .await
        .unwrap();
    assert!(hidden.is_empty(), "临期查询必须在 SQL 层应用仓库集合");

    sqlx::query(
        "INSERT INTO audit_logs (id,tenant_id,user_id,action,object_type,object_id,detail) \
         VALUES (gen_random_uuid(),$1,NULL,'stock.expired_release','stock_bill',$2, \
                 '{\"reason\":\"PG 放行审计验证\"}'::jsonb)",
    )
    .bind(tenant.as_uuid())
    .bind(sale.id.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let audits = query
        .list_expired_release_audits(tenant, &readable, Some(warehouse), 20, 0)
        .await
        .unwrap();
    assert_eq!(audits.total, 1);
    assert_eq!(audits.items.len(), 1);
    assert_eq!(audits.items[0].bill_id, sale.id.as_uuid());
    assert_eq!(audits.items[0].reason, "PG 放行审计验证");
    let hidden_audits = query
        .list_expired_release_audits(tenant, &no_access, None, 20, 0)
        .await
        .unwrap();
    assert_eq!(hidden_audits.total, 0, "审计不得绕过单据仓库可读范围");
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_snapshot_recount_and_specified_gain_cost_work_with_zero_snapshot() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    let repository = PgStockBillRepository::new(pool.clone());
    sqlx::query(
        "INSERT INTO system_settings (id,tenant_id,setting_key,value_json) \
         VALUES (gen_random_uuid(),$1,'inventory.check.freeze_mode','\"snapshot\"'::jsonb), \
                (gen_random_uuid(),$1,'inventory.check.gain_cost_method','\"specified\"'::jsonb)",
    )
    .bind(tenant.as_uuid())
    .execute(&pool)
    .await
    .unwrap();

    let mut incoming = bill(tenant, warehouse, sku, "PI-PG-RECOUNT-FUND");
    incoming.details[0].quantity = Qty4::from_raw(100_000);
    repository
        .create(&incoming, "pg-recount-fund-create")
        .await
        .unwrap();
    incoming.transition(StockBillStatus::Submitted).unwrap();
    let saved = repository
        .save_status(&incoming, "pg-recount-fund-submit")
        .await
        .unwrap();
    incoming.version = saved.version;
    incoming.transition(StockBillStatus::Approved).unwrap();
    let saved = repository
        .save_status(&incoming, "pg-recount-fund-approve")
        .await
        .unwrap();
    incoming.version = saved.version;
    repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: incoming.id,
                lines: vec![],
                idempotency_key: "pg-recount-fund-execute".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();

    let mut count = bill_of_type(
        tenant,
        warehouse,
        sku,
        "CK-PG-RECOUNT",
        StockBillType::Check,
        None,
    );
    count.details[0].quantity = Qty4::ZERO;
    count.details[0].unit_price = Some(Price6::from_raw(4_250_000));
    let detail_id = count.details[0].id;
    repository
        .create(&count, "pg-recount-count-create")
        .await
        .unwrap();
    count.transition(StockBillStatus::Submitted).unwrap();
    let saved = repository
        .save_status(&count, "pg-recount-count-submit")
        .await
        .unwrap();
    count.version = saved.version;

    let mut sale = bill_of_type(
        tenant,
        warehouse,
        sku,
        "SO-PG-RECOUNT",
        StockBillType::SaleOut,
        None,
    );
    sale.details[0].quantity = Qty4::from_raw(30_000);
    repository
        .create(&sale, "pg-recount-sale-create")
        .await
        .unwrap();
    sale.transition(StockBillStatus::Submitted).unwrap();
    let saved = repository
        .save_status(&sale, "pg-recount-sale-submit")
        .await
        .unwrap();
    sale.version = saved.version;
    sale.transition(StockBillStatus::Approved).unwrap();
    let saved = repository
        .save_status(&sale, "pg-recount-sale-approve")
        .await
        .unwrap();
    sale.version = saved.version;
    repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: sale.id,
                lines: vec![],
                idempotency_key: "pg-recount-sale-execute".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();

    let (recounted, changes) = repository.recount_check(tenant, count.id).await.unwrap();
    assert_eq!(recounted.details[0].quantity, Qty4::from_raw(70_000));
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].previous_quantity, Qty4::from_raw(100_000));

    count = recounted;
    count.transition(StockBillStatus::Approved).unwrap();
    let saved = repository
        .save_status(&count, "pg-recount-count-approve")
        .await
        .unwrap();
    count.version = saved.version;
    let closed = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: count.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(80_000),
                    cost_layer_id: None,
                }],
                idempotency_key: "pg-recount-count-execute".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(closed.status, StockBillStatus::Closed);
    assert_eq!(closed.details[0].cost_amount.unwrap().to_string(), "4.2500");
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_sale_bill_executes_from_the_explicitly_selected_cost_layer() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    sqlx::query(
        "INSERT INTO system_settings (id,tenant_id,setting_key,value_json) \
         VALUES ('44444444-4444-7444-8444-444444444444',$1,'inventory.costing_method',$2::jsonb) \
         ON CONFLICT (tenant_id,setting_key) DO UPDATE SET value_json=excluded.value_json",
    )
    .bind(tenant.as_uuid())
    .bind("\"specific\"")
    .execute(&pool)
    .await
    .unwrap();

    let ledger = PgStockLedger::new(pool.clone());
    for (line, cost) in [("pg-spec-bill-in-1", "2"), ("pg-spec-bill-in-2", "5")] {
        ledger
            .post(&LedgerEntry {
                tenant_id: tenant,
                warehouse_id: warehouse,
                sku_id: sku,
                batch_no: String::new(),
                expire_date: None,
                direction: LedgerDirection::In,
                movement_type: "purchase_receipt".into(),
                quantity: "10".parse().unwrap(),
                unit_cost: cost.parse().unwrap(),
                cost_override: None,
                cost_layer_id: None,
                allow_negative_stock: false,
                expired_release: false,
                released_reserved_quantity: Qty4::ZERO,
                reference_type: "test_bill".into(),
                reference_id: "layer-seed".into(),
                bill_id: None,
                bill_detail_id: None,
                source_line_key: line.into(),
                request_key: format!("request-{line}"),
                occurred_at: Utc::now(),
            })
            .await
            .unwrap();
    }
    let layer_ids: Vec<uuid::Uuid> =
        sqlx::query_scalar("SELECT id FROM cost_layers ORDER BY sequence")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(layer_ids.len(), 2);

    let repository = PgStockBillRepository::new(pool.clone());
    let mut sale = bill_of_type(
        tenant,
        warehouse,
        sku,
        "SO-SPEC-PG-001",
        StockBillType::SaleOut,
        None,
    );
    let detail_id = sale.details[0].id;
    repository.create(&sale, "pg-so-spec-create").await.unwrap();
    sale.transition(StockBillStatus::Submitted).unwrap();
    let submitted = repository
        .save_status(&sale, "pg-so-spec-submit")
        .await
        .unwrap();
    sale.version = submitted.version;
    sale.transition(StockBillStatus::Approved).unwrap();
    let approved = repository
        .save_status(&sale, "pg-so-spec-approve")
        .await
        .unwrap();
    sale.version = approved.version;

    let executed = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: sale.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(40_000),
                    cost_layer_id: Some(CostLayerId::from(layer_ids[1])),
                }],
                idempotency_key: "pg-so-spec-execute".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(executed.details[0].cost_amount.unwrap().raw(), 200_000);

    let out_layer: uuid::Uuid = sqlx::query_scalar(
        "SELECT cost_layer_id FROM stock_cost_flows \
         WHERE direction='out' AND method='specific'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(out_layer, layer_ids[1]);
    let cheap_layer_consumptions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_cost_flows \
         WHERE direction='out' AND cost_layer_id=$1",
    )
    .bind(layer_ids[0])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(cheap_layer_consumptions, 0);
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_fifo_transfer_splits_layers_and_rebuilds_them_at_the_target() {
    let (pool, tenant, source, _transit, target, sku) = fixture_warehouses().await;
    sqlx::query(
        "INSERT INTO system_settings (id,tenant_id,setting_key,value_json) \
         VALUES ('55555555-5555-7555-8555-555555555555',$1,'inventory.costing_method',$2::jsonb) \
         ON CONFLICT (tenant_id,setting_key) DO UPDATE SET value_json=excluded.value_json",
    )
    .bind(tenant.as_uuid())
    .bind("\"fifo\"")
    .execute(&pool)
    .await
    .unwrap();

    let ledger = PgStockLedger::new(pool.clone());
    for (line, cost) in [("pg-fifo-tf-in-1", "2"), ("pg-fifo-tf-in-2", "5")] {
        ledger
            .post(&LedgerEntry {
                tenant_id: tenant,
                warehouse_id: source,
                sku_id: sku,
                batch_no: String::new(),
                expire_date: None,
                direction: LedgerDirection::In,
                movement_type: "purchase_receipt".into(),
                quantity: "10".parse().unwrap(),
                unit_cost: cost.parse().unwrap(),
                cost_override: None,
                cost_layer_id: None,
                allow_negative_stock: false,
                expired_release: false,
                released_reserved_quantity: Qty4::ZERO,
                reference_type: "test_bill".into(),
                reference_id: "layer-seed".into(),
                bill_id: None,
                bill_detail_id: None,
                source_line_key: line.into(),
                request_key: format!("request-{line}"),
                occurred_at: Utc::now(),
            })
            .await
            .unwrap();
    }

    let detail = StockBillDetail::new(
        tenant,
        StockBillId::new(),
        1,
        sku,
        None,
        Qty4::from_raw(150_000),
        None,
    )
    .unwrap();
    let repository = PgStockBillRepository::new(pool.clone());
    let mut transfer = StockBill::new(
        tenant,
        StockBillType::Transfer,
        "TF-FIFO-PG-001",
        Some(source),
        Some(target),
        vec![detail],
    )
    .unwrap();
    let detail_id = transfer.details[0].id;
    repository
        .create(&transfer, "pg-tf-fifo-create")
        .await
        .unwrap();
    transfer.transition(StockBillStatus::Submitted).unwrap();
    let submitted = repository
        .save_status(&transfer, "pg-tf-fifo-submit")
        .await
        .unwrap();
    transfer.version = submitted.version;
    transfer.transition(StockBillStatus::Approved).unwrap();
    let approved = repository
        .save_status(&transfer, "pg-tf-fifo-approve")
        .await
        .unwrap();
    transfer.version = approved.version;

    let executed = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: transfer.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(150_000),
                    cost_layer_id: None,
                }],
                idempotency_key: "pg-tf-fifo-execute".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(executed.status, StockBillStatus::Closed);

    let out_flows: Vec<(rust_decimal::Decimal, rust_decimal::Decimal)> = sqlx::query_as(
        "SELECT qty,unit_cost FROM stock_cost_flows \
         WHERE direction='out' AND method='fifo' AND bill_id=$1 ORDER BY unit_cost",
    )
    .bind(transfer.id.as_uuid())
    .fetch_all(&pool)
    .await
    .unwrap();
    let out_qty: Vec<i64> = out_flows
        .iter()
        .map(|(qty, _)| Qty4::from_decimal(*qty).unwrap().raw())
        .collect();
    let out_cost: Vec<i64> = out_flows
        .iter()
        .map(|(_, cost)| Price6::from_decimal(*cost).unwrap().raw())
        .collect();
    assert_eq!(out_qty, vec![100_000, 50_000]);
    assert_eq!(out_cost, vec![2_000_000, 5_000_000]);

    let target_layers: Vec<(rust_decimal::Decimal, rust_decimal::Decimal)> = sqlx::query_as(
        "SELECT qty,unit_cost FROM cost_layers WHERE warehouse_id=$1 ORDER BY sequence",
    )
    .bind(target.as_uuid())
    .fetch_all(&pool)
    .await
    .unwrap();
    let target_qty: Vec<i64> = target_layers
        .iter()
        .map(|(qty, _)| Qty4::from_decimal(*qty).unwrap().raw())
        .collect();
    let target_cost: Vec<i64> = target_layers
        .iter()
        .map(|(_, cost)| Price6::from_decimal(*cost).unwrap().raw())
        .collect();
    assert_eq!(target_qty, vec![100_000, 50_000]);
    assert_eq!(target_cost, vec![2_000_000, 5_000_000]);

    let issued = ledger
        .post(&LedgerEntry {
            tenant_id: tenant,
            warehouse_id: target,
            sku_id: sku,
            batch_no: String::new(),
            expire_date: None,
            direction: LedgerDirection::Out,
            movement_type: "sales_shipment".into(),
            quantity: "5".parse().unwrap(),
            unit_cost: Price6::ZERO,
            cost_override: None,
            cost_layer_id: None,
            allow_negative_stock: false,
            expired_release: false,
            released_reserved_quantity: Qty4::ZERO,
            reference_type: "test_bill".into(),
            reference_id: "fifo-transfer-target".into(),
            bill_id: None,
            bill_detail_id: None,
            source_line_key: "pg-fifo-transfer-target-issue".into(),
            request_key: "request-pg-fifo-transfer-target-issue".into(),
            occurred_at: Utc::now(),
        })
        .await
        .unwrap();
    assert_eq!(issued.cost_amount.raw(), 100_000);
}

#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn pg_cost_layer_query_returns_open_balances_only() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    sqlx::query(
        "INSERT INTO system_settings (id,tenant_id,setting_key,value_json) \
         VALUES ('66666666-6666-7666-8666-666666666666',$1,'inventory.costing_method',$2::jsonb) \
         ON CONFLICT (tenant_id,setting_key) DO UPDATE SET value_json=excluded.value_json",
    )
    .bind(tenant.as_uuid())
    .bind("\"specific\"")
    .execute(&pool)
    .await
    .unwrap();

    let ledger = PgStockLedger::new(pool.clone());
    for (line, cost) in [("pg-layer-query-in-1", "2"), ("pg-layer-query-in-2", "5")] {
        ledger
            .post(&LedgerEntry {
                tenant_id: tenant,
                warehouse_id: warehouse,
                sku_id: sku,
                batch_no: String::new(),
                expire_date: None,
                direction: LedgerDirection::In,
                movement_type: "purchase_receipt".into(),
                quantity: "10".parse().unwrap(),
                unit_cost: cost.parse().unwrap(),
                cost_override: None,
                cost_layer_id: None,
                allow_negative_stock: false,
                expired_release: false,
                released_reserved_quantity: Qty4::ZERO,
                reference_type: "test_bill".into(),
                reference_id: "layer-query".into(),
                bill_id: None,
                bill_detail_id: None,
                source_line_key: line.into(),
                request_key: format!("request-{line}"),
                occurred_at: Utc::now(),
            })
            .await
            .unwrap();
    }
    let layer_ids: Vec<uuid::Uuid> =
        sqlx::query_scalar("SELECT id FROM cost_layers ORDER BY sequence")
            .fetch_all(&pool)
            .await
            .unwrap();
    ledger
        .post(&LedgerEntry {
            tenant_id: tenant,
            warehouse_id: warehouse,
            sku_id: sku,
            batch_no: String::new(),
            expire_date: None,
            direction: LedgerDirection::Out,
            movement_type: "sales_shipment".into(),
            quantity: "4".parse().unwrap(),
            unit_cost: Price6::ZERO,
            cost_override: None,
            cost_layer_id: Some(layer_ids[1]),
            allow_negative_stock: false,
            expired_release: false,
            released_reserved_quantity: Qty4::ZERO,
            reference_type: "test_bill".into(),
            reference_id: "layer-query".into(),
            bill_id: None,
            bill_detail_id: None,
            source_line_key: "pg-layer-query-out".into(),
            request_key: "request-pg-layer-query-out".into(),
            occurred_at: Utc::now(),
        })
        .await
        .unwrap();

    let query = PgStockQueryRepository::new(pool.clone());
    let layers = query
        .list_cost_layers(tenant, None, warehouse, sku, 50)
        .await
        .unwrap();
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[0].id, layer_ids[0]);
    assert_eq!(layers[0].quantity, Qty4::from_raw(100_000).to_string());
    assert_eq!(layers[0].unit_cost, Price6::from_raw(2_000_000).to_string());
    assert_eq!(layers[1].id, layer_ids[1]);
    assert_eq!(layers[1].quantity, Qty4::from_raw(60_000).to_string());
    assert_eq!(layers[1].unit_cost, Price6::from_raw(5_000_000).to_string());
    assert_eq!(layers[1].amount, Money4::from_raw(300_000).to_string());

    let other = query
        .list_cost_layers(tenant, None, WarehouseId::new(), sku, 50)
        .await
        .unwrap();
    assert!(other.is_empty());
}
