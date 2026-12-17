#![cfg(feature = "sqlite")]

use chrono::Utc;
use jxc_application::{
    ExecuteStockBill, ExecuteStockBillLine, LedgerDirection, LedgerEntry, Migrator,
    StockBillRepository, StockLedger, StockLedgerQueryRepository,
};
use jxc_domain::*;
use jxc_infrastructure::{
    SqliteMigrator, SqliteStockBillRepository, SqliteStockLedger, SqliteStockQueryRepository,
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
    let (tenant, warehouse, sku) = seed(&pool).await;
    (pool, tenant, warehouse, sku)
}

async fn seed(pool: &sqlx::SqlitePool) -> (TenantId, WarehouseId, SkuId) {
    let pool = pool.clone();
    let tenant = TenantId::new();
    let unit = UnitId::new();
    let goods = Goods::new(
        tenant,
        "G-BILL",
        "单据商品",
        None,
        "个",
        None,
        GoodsFlags::default(),
    )
    .unwrap();
    let warehouse = Warehouse::new(tenant, "W-BILL".into(), "单据仓".into(), None).unwrap();
    let sku = Sku::new(
        tenant,
        goods.id,
        "SKU-BILL",
        "个",
        Rate6::from_raw(1_000_000),
        None,
        None,
    )
    .unwrap();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'单据测试')")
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
    sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES (?1,?2,'G-BILL','单据商品',?3)")
        .bind(goods.id.to_string())
        .bind(tenant.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-BILL','单据仓')")
        .bind(warehouse.id.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES (?1,?2,?3,'SKU-BILL',?4,1000000)")
        .bind(sku.id.to_string())
        .bind(tenant.to_string())
        .bind(goods.id.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
    (tenant, warehouse.id, sku.id)
}

fn bill(tenant: TenantId, warehouse: WarehouseId, sku: SkuId, bill_no: &str) -> StockBill {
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
        StockBillType::PurchaseIn,
        bill_no,
        Some(warehouse),
        None,
        vec![detail],
    )
    .unwrap()
}

#[tokio::test]
async fn purchase_bill_executes_partially_then_closes_with_cost_snapshot() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    let repository = SqliteStockBillRepository::new(pool.clone());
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
    let detail_id = detail.id;
    let mut bill = StockBill::new(
        tenant,
        StockBillType::PurchaseIn,
        "PI-TEST-001",
        Some(warehouse),
        None,
        vec![detail],
    )
    .unwrap();
    repository.create(&bill, "bill-create-0001").await.unwrap();

    // Draft/submitted bills never post stock; approval is a separate transition.
    let draft_flows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(draft_flows, 0);
    assert!(
        repository
            .execute(
                tenant,
                ExecuteStockBill {
                    bill_id: bill.id,
                    lines: vec![],
                    idempotency_key: "execute-draft".into(),
                    release_expired: false,
                },
            )
            .await
            .is_err(),
        "草稿单不能记账"
    );
    bill.transition(StockBillStatus::Submitted).unwrap();
    repository
        .save_status(&bill, "bill-submit-0001")
        .await
        .unwrap();
    bill.version += 1;
    bill.transition(StockBillStatus::Approved).unwrap();
    repository
        .save_status(&bill, "bill-approve-0001")
        .await
        .unwrap();
    let submitted_flows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(submitted_flows, 0, "提交和审核状态迁移本身不记账");

    let first = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: bill.id,
                lines: vec![jxc_application::ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(40_000),
                    cost_layer_id: None,
                }],
                idempotency_key: "execute-1".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(first.status, StockBillStatus::Executing);
    assert_eq!(first.details[0].executed_quantity.raw(), 40_000);
    assert_eq!(first.details[0].cost_amount.unwrap().raw(), 80_000);

    let second = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: bill.id,
                lines: vec![jxc_application::ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(60_000),
                    cost_layer_id: None,
                }],
                idempotency_key: "execute-2".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(second.status, StockBillStatus::Closed);
    assert_eq!(second.details[0].executed_quantity.raw(), 100_000);
    assert_eq!(second.details[0].cost_amount.unwrap().raw(), 200_000);
    assert_eq!(second.details[0].cost_price.unwrap().raw(), 2_000_000);

    let stock_qty: i64 = sqlx::query_scalar("SELECT qty FROM stocks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stock_qty, 100_000);
    let flow_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(flow_count, 2);

    let replay = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: bill.id,
                lines: vec![jxc_application::ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(60_000),
                    cost_layer_id: None,
                }],
                idempotency_key: "execute-2".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(replay.status, StockBillStatus::Closed);
    assert_eq!(replay.details[0].executed_quantity.raw(), 100_000);
    let flow_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(flow_count, 2, "关闭后的同键重放仍不得新增流水");

    let over_execute = repository
        .execute(
            tenant,
            ExecuteStockBill {
                bill_id: bill.id,
                lines: vec![jxc_application::ExecuteStockBillLine {
                    detail_id,
                    quantity: Qty4::from_raw(1),
                    cost_layer_id: None,
                }],
                idempotency_key: "execute-over".into(),
                release_expired: false,
            },
        )
        .await;
    assert!(over_execute.is_err());
}

#[tokio::test]
async fn status_idempotency_is_bill_scoped_and_returns_persisted_version() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    let repository = SqliteStockBillRepository::new(pool.clone());
    let make_bill = |bill_no: &str| {
        let detail = StockBillDetail::new(
            tenant,
            StockBillId::new(),
            1,
            sku,
            None,
            Qty4::from_raw(10_000),
            None,
        )
        .unwrap();
        StockBill::new(
            tenant,
            StockBillType::OtherIn,
            bill_no,
            Some(warehouse),
            None,
            vec![detail],
        )
        .unwrap()
    };
    let mut first = make_bill("SB-STATUS-1");
    let mut second = make_bill("SB-STATUS-2");
    repository
        .create(&first, "status-create-0001")
        .await
        .unwrap();
    repository
        .create(&second, "status-create-0002")
        .await
        .unwrap();

    first.transition(StockBillStatus::Submitted).unwrap();
    let saved = repository
        .save_status(&first, "status-submit-0001")
        .await
        .unwrap();
    assert_eq!(saved.status, StockBillStatus::Submitted);
    assert_eq!(saved.version, 1);

    // The caller's stale aggregate must not affect the idempotent response.
    first.status = StockBillStatus::Draft;
    first.version = 99;
    let replayed = repository
        .save_status(&first, "status-submit-0001")
        .await
        .unwrap();
    assert_eq!(replayed.id, first.id);
    assert_eq!(replayed.status, StockBillStatus::Submitted);
    assert_eq!(replayed.version, 1);

    let cross_bill = repository.save_status(&second, "status-submit-0001").await;
    assert!(cross_bill.is_err(), "同一状态幂等键不能用于另一张单据");

    let submitted: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM stock_bills WHERE status='submitted'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(submitted, 1);

    second.version = 0;
    second.transition(StockBillStatus::Void).unwrap();
    repository
        .save_status(&second, "status-void-0001")
        .await
        .unwrap();
    assert!(
        repository
            .execute(
                tenant,
                ExecuteStockBill {
                    bill_id: second.id,
                    lines: vec![],
                    idempotency_key: "execute-void".into(),
                    release_expired: false,
                },
            )
            .await
            .is_err(),
        "作废单不能执行"
    );
    let flow_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(flow_count, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sqlite_concurrent_create_status_and_execute_are_idempotent() {
    let path =
        std::env::temp_dir().join(format!("jxc-bill-concurrent-{}.db", uuid::Uuid::now_v7()));
    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(15));
    let pool = SqlitePoolOptions::new()
        .max_connections(6)
        .connect_with(options)
        .await
        .unwrap();
    SqliteMigrator(pool.clone()).migrate().await.unwrap();
    let (tenant, warehouse, sku) = seed(&pool).await;

    let create_payload = bill(tenant, warehouse, sku, "SB-CONCURRENT-1");
    let create_results = futures_util::future::join_all((0..6).map(|_| {
        let repository = SqliteStockBillRepository::new(pool.clone());
        let payload = create_payload.clone();
        async move { repository.create(&payload, "concurrent-create-0001").await }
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
        let repository = SqliteStockBillRepository::new(pool.clone());
        let payload = submitted.clone();
        async move {
            repository
                .save_status(&payload, "concurrent-submit-0001")
                .await
        }
    }))
    .await;
    for result in status_results {
        assert_eq!(result.unwrap().version, 1);
    }

    let mut approved = submitted.clone();
    approved.version = 1;
    approved.transition(StockBillStatus::Approved).unwrap();
    let saved = SqliteStockBillRepository::new(pool.clone())
        .save_status(&approved, "concurrent-approve-0001")
        .await
        .unwrap();
    assert_eq!(saved.version, 2);

    let command = ExecuteStockBill {
        bill_id: saved.id,
        lines: vec![ExecuteStockBillLine {
            detail_id: saved.details[0].id,
            quantity: Qty4::from_raw(40_000),
            cost_layer_id: None,
        }],
        idempotency_key: "concurrent-execute-0001".into(),
        release_expired: false,
    };
    let execution_results = futures_util::future::join_all((0..6).map(|_| {
        let repository = SqliteStockBillRepository::new(pool.clone());
        let command = command.clone();
        async move { repository.execute(tenant, command).await }
    }))
    .await;
    for result in execution_results {
        let bill = result.unwrap();
        assert_eq!(bill.status, StockBillStatus::Executing);
        assert_eq!(bill.details[0].executed_quantity.raw(), 40_000);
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
    let stock_qty: i64 = sqlx::query_scalar("SELECT qty FROM stocks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stock_qty, 40_000);

    // Two different execution keys for the same remaining quantity race on the
    // bill header. Serialization/version checks must prevent double posting.
    let current = SqliteStockBillRepository::new(pool.clone())
        .find(tenant, saved.id)
        .await
        .unwrap()
        .unwrap();
    let remaining = current.details[0].remaining_quantity().unwrap();
    let detail_id = current.details[0].id;
    let bill_id = current.id;
    let competing = futures_util::future::join_all((0..2).map(|index| {
        let repository = SqliteStockBillRepository::new(pool.clone());
        let command = ExecuteStockBill {
            bill_id,
            lines: vec![ExecuteStockBillLine {
                detail_id,
                quantity: remaining,
                cost_layer_id: None,
            }],
            idempotency_key: format!("concurrent-compete-000{index}"),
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
    assert_eq!(flow_count, 2, "竞争失败方不得生成第二条入库流水");

    pool.close().await;
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
}

#[tokio::test]
async fn sale_bill_executes_from_the_explicitly_selected_cost_layer() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    sqlx::query(
        "INSERT INTO system_settings (id,tenant_id,setting_key,value_json) \
         VALUES ('44444444-4444-7444-8444-444444444444',?1,'inventory.costing_method','\"specific\"')",
    )
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let ledger = SqliteStockLedger::new(pool.clone());
    for (line, cost) in [("spec-bill-in-1", "2"), ("spec-bill-in-2", "5")] {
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
        sqlx::query_scalar::<_, String>("SELECT id FROM cost_layers ORDER BY sequence")
            .fetch_all(&pool)
            .await
            .unwrap()
            .into_iter()
            .map(|id| id.parse().unwrap())
            .collect();
    assert_eq!(layer_ids.len(), 2);

    let detail = StockBillDetail::new(
        tenant,
        StockBillId::new(),
        1,
        sku,
        None,
        Qty4::from_raw(40_000),
        Some(Price6::from_raw(9_000_000)),
    )
    .unwrap();
    let repository = SqliteStockBillRepository::new(pool.clone());
    let mut sale = StockBill::new(
        tenant,
        StockBillType::SaleOut,
        "SO-SPEC-001",
        Some(warehouse),
        None,
        vec![detail],
    )
    .unwrap();
    let detail_id = sale.details[0].id;
    repository.create(&sale, "so-spec-create").await.unwrap();
    sale.transition(StockBillStatus::Submitted).unwrap();
    let submitted = repository
        .save_status(&sale, "so-spec-submit")
        .await
        .unwrap();
    sale.version = submitted.version;
    sale.transition(StockBillStatus::Approved).unwrap();
    let approved = repository
        .save_status(&sale, "so-spec-approve")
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
                idempotency_key: "so-spec-execute".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(executed.status, StockBillStatus::Closed);
    assert_eq!(executed.details[0].cost_amount.unwrap().raw(), 200_000);

    let out_layer: String = sqlx::query_scalar(
        "SELECT cost_layer_id FROM stock_cost_flows \
         WHERE direction='out' AND method='specific'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(out_layer, layer_ids[1].to_string());
    let cheap_layer_consumptions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_cost_flows \
         WHERE direction='out' AND cost_layer_id=?1",
    )
    .bind(layer_ids[0].to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(cheap_layer_consumptions, 0);
}

#[tokio::test]
async fn fifo_transfer_splits_layers_and_rebuilds_them_at_the_target() {
    let (pool, tenant, source, sku) = fixture().await;
    let target = Warehouse::new(
        tenant,
        "W-TRANSFER-TARGET".into(),
        "调拨目标仓".into(),
        None,
    )
    .unwrap();
    sqlx::query("INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,?3,?4)")
        .bind(target.id.to_string())
        .bind(tenant.to_string())
        .bind("W-TRANSFER-TARGET")
        .bind("调拨目标仓")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO system_settings (id,tenant_id,setting_key,value_json) \
         VALUES ('55555555-5555-7555-8555-555555555555',?1,'inventory.costing_method','\"fifo\"')",
    )
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let ledger = SqliteStockLedger::new(pool.clone());
    for (line, cost) in [("fifo-tf-in-1", "2"), ("fifo-tf-in-2", "5")] {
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
    let repository = SqliteStockBillRepository::new(pool.clone());
    let mut transfer = StockBill::new(
        tenant,
        StockBillType::Transfer,
        "TF-FIFO-001",
        Some(source),
        Some(target.id),
        vec![detail],
    )
    .unwrap();
    let detail_id = transfer.details[0].id;
    repository
        .create(&transfer, "tf-fifo-create")
        .await
        .unwrap();
    transfer.transition(StockBillStatus::Submitted).unwrap();
    let submitted = repository
        .save_status(&transfer, "tf-fifo-submit")
        .await
        .unwrap();
    transfer.version = submitted.version;
    transfer.transition(StockBillStatus::Approved).unwrap();
    let approved = repository
        .save_status(&transfer, "tf-fifo-approve")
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
                idempotency_key: "tf-fifo-execute".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(executed.status, StockBillStatus::Closed);

    let out_flows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT qty,unit_cost FROM stock_cost_flows \
         WHERE direction='out' AND method='fifo' AND bill_id=?1 ORDER BY unit_cost",
    )
    .bind(transfer.id.to_string())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(out_flows, vec![(100_000, 2_000_000), (50_000, 5_000_000)]);

    let target_layers: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT qty,unit_cost FROM cost_layers WHERE warehouse_id=?1 ORDER BY sequence",
    )
    .bind(target.id.to_string())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        target_layers,
        vec![(100_000, 2_000_000), (50_000, 5_000_000)]
    );

    let issued = ledger
        .post(&LedgerEntry {
            tenant_id: tenant,
            warehouse_id: target.id,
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
            source_line_key: "fifo-transfer-target-issue".into(),
            request_key: "request-fifo-transfer-target-issue".into(),
            occurred_at: Utc::now(),
        })
        .await
        .unwrap();
    assert_eq!(issued.cost_amount.raw(), 100_000);
}

#[tokio::test]
async fn cost_layer_query_returns_open_balances_only() {
    let (pool, tenant, warehouse, sku) = fixture().await;
    sqlx::query(
        "INSERT INTO system_settings (id,tenant_id,setting_key,value_json) \
         VALUES ('66666666-6666-7666-8666-666666666666',?1,'inventory.costing_method','\"specific\"')",
    )
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let ledger = SqliteStockLedger::new(pool.clone());
    for (line, cost) in [("layer-query-in-1", "2"), ("layer-query-in-2", "5")] {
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
        sqlx::query_scalar::<_, String>("SELECT id FROM cost_layers ORDER BY sequence")
            .fetch_all(&pool)
            .await
            .unwrap()
            .into_iter()
            .map(|id| id.parse().unwrap())
            .collect();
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
            source_line_key: "layer-query-out".into(),
            request_key: "request-layer-query-out".into(),
            occurred_at: Utc::now(),
        })
        .await
        .unwrap();

    let query = SqliteStockQueryRepository::new(pool.clone());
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
