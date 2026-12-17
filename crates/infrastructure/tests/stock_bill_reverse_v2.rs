#![cfg(any(feature = "sqlite", feature = "postgres"))]

#[cfg(feature = "sqlite")]
mod sqlite_tests {
    use jxc_application::{
        ExecuteStockBill, ExecuteStockBillLine, Migrator, StockBillRepository,
        StockLedgerQueryRepository,
    };
    use jxc_domain::*;
    use jxc_infrastructure::{
        SqliteMigrator, SqliteStockBillRepository, SqliteStockQueryRepository,
    };
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::collections::BTreeSet;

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
        let actor = UserId::new();
        let unit = UnitId::new();
        let goods = Goods::new(
            tenant,
            "G-REVERSE",
            "反审核商品",
            None,
            "个",
            None,
            GoodsFlags::default(),
        )
        .unwrap();
        let warehouse =
            Warehouse::new(tenant, "W-REVERSE".into(), "反审核仓".into(), None).unwrap();
        let sku = Sku::new(
            tenant,
            goods.id,
            "SKU-REVERSE",
            "个",
            Rate6::from_raw(1_000_000),
            None,
            None,
        )
        .unwrap();
        sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'反审核测试')")
            .bind(tenant.to_string())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'reverse-admin','x','反审核管理员','admin',1)",
        )
        .bind(actor.to_string())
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
         VALUES (?1,?2,'G-REVERSE','反审核商品',?3)",
        )
        .bind(goods.id.to_string())
        .bind(tenant.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-REVERSE','反审核仓')",
        )
        .bind(warehouse.id.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) \
         VALUES (?1,?2,?3,'SKU-REVERSE',?4,1000000)",
        )
        .bind(sku.id.to_string())
        .bind(tenant.to_string())
        .bind(goods.id.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
        (pool, tenant, warehouse.id, sku.id, actor)
    }

    async fn approved_receipt(
        repo: &SqliteStockBillRepository,
        tenant: TenantId,
        warehouse: WarehouseId,
        sku: SkuId,
        bill_no: &str,
        qty: i64,
        cost: i64,
    ) -> StockBill {
        let detail = StockBillDetail::new(
            tenant,
            StockBillId::new(),
            1,
            sku,
            None,
            Qty4::from_raw(qty),
            Some(Price6::from_raw(cost)),
        )
        .unwrap();
        let mut bill = StockBill::new(
            tenant,
            StockBillType::PurchaseIn,
            bill_no,
            Some(warehouse),
            None,
            vec![detail],
        )
        .unwrap();
        repo.create(&bill, &format!("{bill_no}-create"))
            .await
            .unwrap();
        bill.transition(StockBillStatus::Submitted).unwrap();
        let saved = repo
            .save_status(&bill, &format!("{bill_no}-submit"))
            .await
            .unwrap();
        bill.version = saved.version;
        bill.transition(StockBillStatus::Approved).unwrap();
        let saved = repo
            .save_status(&bill, &format!("{bill_no}-approve"))
            .await
            .unwrap();
        bill.version = saved.version;
        bill
    }

    async fn execute(
        repo: &SqliteStockBillRepository,
        tenant: TenantId,
        bill_id: StockBillId,
        key: &str,
    ) {
        repo.execute(
            tenant,
            ExecuteStockBill {
                bill_id,
                lines: vec![],
                idempotency_key: key.into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn reverse_receipt_restores_stock_cost_and_status_idempotently() {
        let (pool, tenant, warehouse, sku, actor) = fixture().await;
        let repo = SqliteStockBillRepository::new(pool.clone());
        let bill = approved_receipt(
            &repo,
            tenant,
            warehouse,
            sku,
            "PI-REV-001",
            100_000,
            2_000_000,
        )
        .await;
        execute(&repo, tenant, bill.id, "rev-execute-1").await;

        let reversed = repo
            .reverse_execute(tenant, bill.id, actor, "reverse-request-1")
            .await
            .unwrap();
        assert_eq!(reversed.status, StockBillStatus::Approved);
        assert_eq!(reversed.details[0].executed_quantity, Qty4::ZERO);
        assert_eq!(reversed.details[0].cost_amount, None);

        let stock: (i64, i64, i64) = sqlx::query_as(
            "SELECT qty,avg_cost,total_amount FROM stocks WHERE tenant_id=?1 AND sku_id=?2",
        )
        .bind(tenant.to_string())
        .bind(sku.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(stock, (0, 0, 0));
        let active_cost_flows: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM stock_cost_flows WHERE tenant_id=?1 AND reversed=0",
        )
        .bind(tenant.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(active_cost_flows, 1, "只保留反向成本流水");

        let replay = repo
            .reverse_execute(tenant, bill.id, actor, "reverse-request-1")
            .await
            .unwrap();
        assert_eq!(replay.version, reversed.version);
        let flow_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows WHERE tenant_id=?1")
                .bind(tenant.to_string())
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(flow_count, 2, "重复反审核不新增流水");

        let report = SqliteStockQueryRepository::new(pool.clone())
            .reconcile_stocks(
                tenant,
                &BTreeSet::from([warehouse]),
                Some(warehouse),
                chrono::Utc::now(),
            )
            .await
            .unwrap();
        assert!(report.balanced, "反审核后应对账平衡: {:?}", report.issues);
    }

    #[tokio::test]
    async fn later_outbound_blocks_reversing_receipt_but_outbound_itself_can_reverse() {
        let (pool, tenant, warehouse, sku, actor) = fixture().await;
        let repo = SqliteStockBillRepository::new(pool.clone());
        let receipt = approved_receipt(
            &repo,
            tenant,
            warehouse,
            sku,
            "PI-REV-002",
            100_000,
            2_000_000,
        )
        .await;
        execute(&repo, tenant, receipt.id, "rev2-receipt-exec").await;

        // Raise the average with a second receipt so reversing the first outbound
        // later must use its original cost, not the new average.
        let second = approved_receipt(
            &repo,
            tenant,
            warehouse,
            sku,
            "PI-REV-003",
            100_000,
            4_000_000,
        )
        .await;
        execute(&repo, tenant, second.id, "rev2-second-exec").await;

        let mut out_detail = StockBillDetail::new(
            tenant,
            StockBillId::new(),
            1,
            sku,
            None,
            Qty4::from_raw(40_000),
            None,
        )
        .unwrap();
        out_detail.cost_amount = None;
        let mut outbound = StockBill::new(
            tenant,
            StockBillType::OtherOut,
            "OO-REV-001",
            Some(warehouse),
            None,
            vec![out_detail],
        )
        .unwrap();
        repo.create(&outbound, "rev2-out-create").await.unwrap();
        outbound.transition(StockBillStatus::Submitted).unwrap();
        let saved = repo
            .save_status(&outbound, "rev2-out-submit")
            .await
            .unwrap();
        outbound.version = saved.version;
        outbound.transition(StockBillStatus::Approved).unwrap();
        let saved = repo
            .save_status(&outbound, "rev2-out-approve")
            .await
            .unwrap();
        outbound.version = saved.version;
        execute(&repo, tenant, outbound.id, "rev2-out-exec").await;

        let error = repo
            .reverse_execute(tenant, receipt.id, actor, "rev2-receipt-blocked")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("后续库存消耗"), "{error}");
        let error = repo
            .reverse_execute(tenant, second.id, actor, "rev2-second-blocked")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("后续库存消耗"), "{error}");

        // The outbound is the latest quantity movement and may be reversed. Its
        // original cost was 3.0/unit (40 × 3 = 120), despite the later reversal
        // happening after the average changed.
        let reversed = repo
            .reverse_execute(tenant, outbound.id, actor, "rev2-out-reverse")
            .await
            .unwrap();
        assert_eq!(reversed.status, StockBillStatus::Approved);
        let stock: (i64, i64, i64) = sqlx::query_as(
            "SELECT qty,avg_cost,total_amount FROM stocks WHERE tenant_id=?1 AND sku_id=?2",
        )
        .bind(tenant.to_string())
        .bind(sku.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(stock.0, 200_000);
        assert_eq!(stock.2, 600_000, "出库原成本 120 被精确加回");
    }

    #[tokio::test]
    async fn cost_adjust_reverse_restores_previous_average() {
        let (pool, tenant, warehouse, sku, actor) = fixture().await;
        let repo = SqliteStockBillRepository::new(pool.clone());
        let receipt = approved_receipt(
            &repo,
            tenant,
            warehouse,
            sku,
            "PI-REV-ADJ-01",
            100_000,
            2_000_000,
        )
        .await;
        execute(&repo, tenant, receipt.id, "rev-adj-receipt-exec").await;

        let detail = StockBillDetail::new(
            tenant,
            StockBillId::new(),
            1,
            sku,
            None,
            Qty4::from_raw(10_000),
            Some(Price6::from_raw(3_600_000)),
        )
        .unwrap();
        let mut adjustment = StockBill::new(
            tenant,
            StockBillType::CostAdjust,
            "CA-REV-ADJ-02",
            Some(warehouse),
            None,
            vec![detail],
        )
        .unwrap();
        repo.create(&adjustment, "rev-adj-create").await.unwrap();
        adjustment.transition(StockBillStatus::Submitted).unwrap();
        let saved = repo
            .save_status(&adjustment, "rev-adj-submit")
            .await
            .unwrap();
        adjustment.version = saved.version;
        adjustment.transition(StockBillStatus::Approved).unwrap();
        let saved = repo
            .save_status(&adjustment, "rev-adj-approve")
            .await
            .unwrap();
        adjustment.version = saved.version;
        execute(&repo, tenant, adjustment.id, "rev-adj-exec").await;
        let after: (i64, i64, i64) = sqlx::query_as(
            "SELECT qty,avg_cost,total_amount FROM stocks WHERE tenant_id=?1 AND sku_id=?2",
        )
        .bind(tenant.to_string())
        .bind(sku.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(after, (100_000, 3_600_000, 360_000));

        let reversed = repo
            .reverse_execute(tenant, adjustment.id, actor, "rev-adj-reverse")
            .await
            .unwrap();
        assert_eq!(reversed.status, StockBillStatus::Approved);
        let restored: (i64, i64, i64) = sqlx::query_as(
            "SELECT qty,avg_cost,total_amount FROM stocks WHERE tenant_id=?1 AND sku_id=?2",
        )
        .bind(tenant.to_string())
        .bind(sku.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(restored, (100_000, 2_000_000, 200_000));
    }

    #[tokio::test]
    async fn later_cost_adjustment_blocks_receipt_but_not_following_receipt() {
        let (pool, tenant, warehouse, sku, actor) = fixture().await;
        let repo = SqliteStockBillRepository::new(pool.clone());
        let first = approved_receipt(
            &repo,
            tenant,
            warehouse,
            sku,
            "PI-REV-GUARD-ADJ-1",
            100_000,
            2_000_000,
        )
        .await;
        execute(&repo, tenant, first.id, "guard-adj-first-exec").await;

        let second = approved_receipt(
            &repo,
            tenant,
            warehouse,
            sku,
            "PI-REV-GUARD-ADJ-2",
            100_000,
            2_200_000,
        )
        .await;
        execute(&repo, tenant, second.id, "guard-adj-second-exec").await;

        let detail = StockBillDetail::new(
            tenant,
            StockBillId::new(),
            1,
            sku,
            None,
            Qty4::from_raw(10_000),
            Some(Price6::from_raw(2_500_000)),
        )
        .unwrap();
        let mut adjustment = StockBill::new(
            tenant,
            StockBillType::CostAdjust,
            "CA-REV-GUARD-ADJ",
            Some(warehouse),
            None,
            vec![detail],
        )
        .unwrap();
        repo.create(&adjustment, "guard-adj-create").await.unwrap();
        adjustment.transition(StockBillStatus::Submitted).unwrap();
        let saved = repo
            .save_status(&adjustment, "guard-adj-submit")
            .await
            .unwrap();
        adjustment.version = saved.version;
        adjustment.transition(StockBillStatus::Approved).unwrap();
        let saved = repo
            .save_status(&adjustment, "guard-adj-approve")
            .await
            .unwrap();
        adjustment.version = saved.version;
        execute(&repo, tenant, adjustment.id, "guard-adj-exec").await;

        let error = repo
            .reverse_execute(tenant, first.id, actor, "guard-adj-first-blocked")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("后续库存消耗"), "{error}");

        // An ordinary later inbound is not a consumption of the adjusted
        // stock. Once the adjustment itself is reversed, the later receipt may
        // be reversed even though it follows the adjustment flow.
        repo.reverse_execute(tenant, adjustment.id, actor, "guard-adj-reverse-adjust")
            .await
            .unwrap();
        let reversed_second = repo
            .reverse_execute(tenant, second.id, actor, "guard-adj-reverse-second")
            .await
            .unwrap();
        assert_eq!(reversed_second.status, StockBillStatus::Approved);
    }

    #[tokio::test]
    async fn partial_multi_line_and_zero_difference_count_can_be_reversed() {
        let (pool, tenant, warehouse, sku, actor) = fixture().await;
        let repo = SqliteStockBillRepository::new(pool.clone());
        let other_sku = {
            let id = SkuId::new();
            let goods_id: String =
                sqlx::query_scalar("SELECT goods_id FROM skus WHERE tenant_id=?1 AND id=?2")
                    .bind(tenant.to_string())
                    .bind(sku.to_string())
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            sqlx::query(
                "INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) \
                 VALUES (?1,?2,?3,'SKU-REVERSE-2', \
                   (SELECT unit_id FROM skus WHERE tenant_id=?2 AND id=?4),1000000)",
            )
            .bind(id.to_string())
            .bind(tenant.to_string())
            .bind(goods_id)
            .bind(sku.to_string())
            .execute(&pool)
            .await
            .unwrap();
            id
        };
        let line1 = StockBillDetail::new(
            tenant,
            StockBillId::new(),
            1,
            sku,
            None,
            Qty4::from_raw(100_000),
            Some(Price6::from_raw(2_000_000)),
        )
        .unwrap();
        let line2 = StockBillDetail::new(
            tenant,
            StockBillId::new(),
            2,
            other_sku,
            None,
            Qty4::from_raw(50_000),
            Some(Price6::from_raw(3_000_000)),
        )
        .unwrap();
        let mut receipt = StockBill::new(
            tenant,
            StockBillType::PurchaseIn,
            "PI-REV-PARTIAL",
            Some(warehouse),
            None,
            vec![line1, line2],
        )
        .unwrap();
        repo.create(&receipt, "rev-partial-create").await.unwrap();
        receipt.transition(StockBillStatus::Submitted).unwrap();
        let saved = repo
            .save_status(&receipt, "rev-partial-submit")
            .await
            .unwrap();
        receipt.version = saved.version;
        receipt.transition(StockBillStatus::Approved).unwrap();
        let saved = repo
            .save_status(&receipt, "rev-partial-approve")
            .await
            .unwrap();
        receipt.version = saved.version;
        repo.execute(
            tenant,
            ExecuteStockBill {
                bill_id: receipt.id,
                lines: vec![ExecuteStockBillLine {
                    detail_id: receipt.details[0].id,
                    quantity: Qty4::from_raw(40_000),
                    cost_layer_id: None,
                }],
                idempotency_key: "rev-partial-exec-first".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
        let reversed = repo
            .reverse_execute(tenant, receipt.id, actor, "rev-partial-reverse")
            .await
            .unwrap();
        assert_eq!(reversed.status, StockBillStatus::Approved);
        assert_eq!(reversed.details[0].executed_quantity, Qty4::ZERO);
        assert_eq!(reversed.details[1].executed_quantity, Qty4::ZERO);

        // A zero-difference count writes an execution row but no stock flow.
        // Restore the first SKU to 10 on a fresh pool key by using a new batch
        // with an explicit receipt, then snapshot that exact quantity.
        let count_receipt = approved_receipt(
            &repo,
            tenant,
            warehouse,
            sku,
            "PI-REV-COUNT-STOCK",
            100_000,
            2_000_000,
        )
        .await;
        execute(&repo, tenant, count_receipt.id, "rev-count-stock-exec").await;
        let count_line =
            StockBillDetail::new_count_snapshot(tenant, StockBillId::new(), 1, sku, None).unwrap();
        let mut count = StockBill::new(
            tenant,
            StockBillType::Check,
            "CHECK-REV-ZERO",
            Some(warehouse),
            None,
            vec![count_line],
        )
        .unwrap();
        count.details[0].quantity = Qty4::from_raw(100_000);
        repo.create(&count, "rev-zero-count-create").await.unwrap();
        count.transition(StockBillStatus::Submitted).unwrap();
        let saved = repo
            .save_status(&count, "rev-zero-count-submit")
            .await
            .unwrap();
        count.version = saved.version;
        count.transition(StockBillStatus::Approved).unwrap();
        let saved = repo
            .save_status(&count, "rev-zero-count-approve")
            .await
            .unwrap();
        count.version = saved.version;
        execute(&repo, tenant, count.id, "rev-zero-count-exec").await;
        let reversed_count = repo
            .reverse_execute(tenant, count.id, actor, "rev-zero-count-reverse")
            .await
            .unwrap();
        assert_eq!(reversed_count.status, StockBillStatus::Approved);
        assert_eq!(reversed_count.details[0].counted_quantity, None);
    }

    #[tokio::test]
    async fn ambiguous_legacy_cost_is_rejected_without_partial_reversal() {
        let (pool, tenant, warehouse, sku, actor) = fixture().await;
        let repo = SqliteStockBillRepository::new(pool.clone());
        let bill = approved_receipt(
            &repo,
            tenant,
            warehouse,
            sku,
            "PI-REV-LEGACY-COST",
            100_000,
            2_000_000,
        )
        .await;
        execute(&repo, tenant, bill.id, "rev-legacy-exec").await;
        // Simulate pre-0047 history and remove the execution's exact cost
        // reference. Two same-detail candidates make amount inference unsafe.
        sqlx::query(
            "UPDATE stock_cost_flows SET stock_flow_id=NULL WHERE tenant_id=?1 AND bill_id=?2",
        )
        .bind(tenant.to_string())
        .bind(bill.id.to_string())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE stock_bill_executions SET stock_cost_flow_id=NULL,stock_flow_id=NULL \
             WHERE tenant_id=?1 AND bill_id=?2",
        )
        .bind(tenant.to_string())
        .bind(bill.id.to_string())
        .execute(&pool)
        .await
        .unwrap();
        let cost_flow_id: String =
            sqlx::query_scalar("SELECT id FROM stock_cost_flows WHERE tenant_id=?1 AND bill_id=?2")
                .bind(tenant.to_string())
                .bind(bill.id.to_string())
                .fetch_one(&pool)
                .await
                .unwrap();
        sqlx::query(
            "INSERT INTO stock_cost_flows \
             (id,tenant_id,warehouse_id,sku_id,batch_no,bill_id,bill_detail_id,direction,qty, \
              unit_cost,amount,method,is_estimated,reversed,occurred_at,created_at) \
             SELECT ?3,tenant_id,warehouse_id,sku_id,batch_no,bill_id,bill_detail_id,direction,qty, \
              unit_cost,amount,method,is_estimated,reversed,occurred_at,created_at \
             FROM stock_cost_flows WHERE id=?1 AND tenant_id=?2",
        )
        .bind(&cost_flow_id)
        .bind(tenant.to_string())
        .bind(uuid::Uuid::new_v4().to_string())
        .execute(&pool)
        .await
        .unwrap();

        let error = repo
            .reverse_execute(tenant, bill.id, actor, "rev-legacy-reverse")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("无法唯一确定"), "{error}");
        let status: String =
            sqlx::query_scalar("SELECT status FROM stock_bills WHERE tenant_id=?1 AND id=?2")
                .bind(tenant.to_string())
                .bind(bill.id.to_string())
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(status, "closed");
        let stock: (i64, i64, i64) = sqlx::query_as(
            "SELECT qty,avg_cost,total_amount FROM stocks WHERE tenant_id=?1 AND sku_id=?2",
        )
        .bind(tenant.to_string())
        .bind(sku.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(stock, (100_000, 2_000_000, 200_000));
    }

    #[tokio::test]
    async fn reversing_return_restores_returnable_quantity() {
        let (pool, tenant, warehouse, sku, actor) = fixture().await;
        let repo = SqliteStockBillRepository::new(pool.clone());
        let purchase = approved_receipt(
            &repo,
            tenant,
            warehouse,
            sku,
            "PI-REV-RET-01",
            100_000,
            2_000_000,
        )
        .await;
        execute(&repo, tenant, purchase.id, "rev-ret-purchase-exec").await;

        let mut return_detail = StockBillDetail::new(
            tenant,
            StockBillId::new(),
            1,
            sku,
            None,
            Qty4::from_raw(20_000),
            None,
        )
        .unwrap();
        return_detail.source_detail_id = Some(purchase.details[0].id.to_string());
        let mut return_out = StockBill::new(
            tenant,
            StockBillType::ReturnOut,
            "RO-REV-RET-01",
            Some(warehouse),
            None,
            vec![return_detail],
        )
        .unwrap();
        return_out.source_bill_id = Some(purchase.id);
        repo.create(&return_out, "rev-ret-create").await.unwrap();
        return_out.transition(StockBillStatus::Submitted).unwrap();
        let saved = repo
            .save_status(&return_out, "rev-ret-submit")
            .await
            .unwrap();
        return_out.version = saved.version;
        return_out.transition(StockBillStatus::Approved).unwrap();
        let saved = repo
            .save_status(&return_out, "rev-ret-approve")
            .await
            .unwrap();
        return_out.version = saved.version;
        execute(&repo, tenant, return_out.id, "rev-ret-exec").await;

        let error = repo
            .reverse_execute(tenant, purchase.id, actor, "rev-ret-purchase-blocked")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("后续库存消耗"), "{error}");

        let reversed = repo
            .reverse_execute(tenant, return_out.id, actor, "rev-ret-reverse")
            .await
            .unwrap();
        assert_eq!(reversed.status, StockBillStatus::Approved);
        // A second return of the same quantity must now see the returned
        // execution excluded from the cumulative return sum.
        let mut second = reversed.clone();
        second.id = StockBillId::new();
        second.bill_no = "RO-REV-RET-02".into();
        second.status = StockBillStatus::Draft;
        second.version = 0;
        second.details[0].id = StockBillDetailId::new();
        second.details[0].bill_id = second.id;
        second.details[0].executed_quantity = Qty4::ZERO;
        repo.create(&second, "rev-ret-second-create").await.unwrap();
        second.transition(StockBillStatus::Submitted).unwrap();
        let saved = repo
            .save_status(&second, "rev-ret-second-submit")
            .await
            .unwrap();
        second.version = saved.version;
        second.transition(StockBillStatus::Approved).unwrap();
        let saved = repo
            .save_status(&second, "rev-ret-second-approve")
            .await
            .unwrap();
        second.version = saved.version;
        execute(&repo, tenant, second.id, "rev-ret-second-exec").await;
    }

    #[tokio::test]
    async fn closed_period_blocks_reverse_and_reopen_allows_it() {
        let (pool, tenant, warehouse, sku, actor) = fixture().await;
        let repo = SqliteStockBillRepository::new(pool.clone());
        let bill = approved_receipt(
            &repo,
            tenant,
            warehouse,
            sku,
            "PI-REV-004",
            10_000,
            2_000_000,
        )
        .await;
        execute(&repo, tenant, bill.id, "rev4-exec").await;
        let period = bill.bill_date.format("%Y-%m").to_string();
        sqlx::query(
            "INSERT INTO accounting_periods \
         (id,tenant_id,period,status,created_at,updated_at) \
         VALUES (?1,?2,?3,'closed',?4,?4)",
        )
        .bind(AccountingPeriodId::new().to_string())
        .bind(tenant.to_string())
        .bind(&period)
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&pool)
        .await
        .unwrap();
        let error = repo
            .reverse_execute(tenant, bill.id, actor, "rev4-blocked-key")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("已结账"), "{error}");
        sqlx::query("DELETE FROM accounting_periods WHERE tenant_id=?1 AND period=?2")
            .bind(tenant.to_string())
            .bind(&period)
            .execute(&pool)
            .await
            .unwrap();
        let reversed = repo
            .reverse_execute(tenant, bill.id, actor, "rev4-allowed-key")
            .await
            .unwrap();
        assert_eq!(reversed.status, StockBillStatus::Approved);
    }
}

#[cfg(feature = "postgres")]
mod postgres_tests {
    #[path = "../support/mod.rs"]
    mod support;

    use jxc_application::{ExecuteStockBill, Migrator, StockBillRepository};
    use jxc_domain::*;
    use jxc_infrastructure::{PgMigrator, PgStockBillRepository};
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
        let actor = UserId::new();
        let unit = UnitId::new();
        let goods = Goods::new(
            tenant,
            "G-REV-PG",
            "PG反审核商品",
            None,
            "个",
            None,
            GoodsFlags::default(),
        )
        .unwrap();
        let warehouse =
            Warehouse::new(tenant, "W-REV-PG".into(), "PG反审核仓".into(), None).unwrap();
        let sku = Sku::new(
            tenant,
            goods.id,
            "SKU-REV-PG",
            "个",
            Rate6::from_raw(1_000_000),
            None,
            None,
        )
        .unwrap();
        sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG反审核')")
            .bind(tenant.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
             VALUES ($1,$2,'reverse-admin','x','反审核管理员','admin',true)",
        )
        .bind(actor.as_uuid())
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
        sqlx::query("INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) VALUES ($1,$2,'G-REV-PG','PG反审核商品',$3)")
            .bind(goods.id.as_uuid()).bind(tenant.as_uuid()).bind(unit.as_uuid()).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO warehouses (id,tenant_id,code,name) VALUES ($1,$2,'W-REV-PG','PG反审核仓')")
            .bind(warehouse.id.as_uuid()).bind(tenant.as_uuid()).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) VALUES ($1,$2,$3,'SKU-REV-PG',$4,1000000)")
            .bind(sku.id.as_uuid()).bind(tenant.as_uuid()).bind(goods.id.as_uuid()).bind(unit.as_uuid()).execute(&pool).await.unwrap();
        (pool, tenant, warehouse.id, sku.id, actor)
    }

    async fn approved_receipt(
        repo: &PgStockBillRepository,
        tenant: TenantId,
        warehouse: WarehouseId,
        sku: SkuId,
        bill_no: &str,
        qty: i64,
        cost: i64,
    ) -> StockBill {
        let detail = StockBillDetail::new(
            tenant,
            StockBillId::new(),
            1,
            sku,
            None,
            Qty4::from_raw(qty),
            Some(Price6::from_raw(cost)),
        )
        .unwrap();
        let mut bill = StockBill::new(
            tenant,
            StockBillType::PurchaseIn,
            bill_no,
            Some(warehouse),
            None,
            vec![detail],
        )
        .unwrap();
        repo.create(&bill, &format!("{bill_no}-create"))
            .await
            .unwrap();
        bill.transition(StockBillStatus::Submitted).unwrap();
        let saved = repo
            .save_status(&bill, &format!("{bill_no}-submit"))
            .await
            .unwrap();
        bill.version = saved.version;
        bill.transition(StockBillStatus::Approved).unwrap();
        let saved = repo
            .save_status(&bill, &format!("{bill_no}-approve"))
            .await
            .unwrap();
        bill.version = saved.version;
        bill
    }

    async fn execute(
        repo: &PgStockBillRepository,
        tenant: TenantId,
        bill_id: StockBillId,
        key: &str,
    ) {
        repo.execute(
            tenant,
            ExecuteStockBill {
                bill_id,
                lines: vec![],
                idempotency_key: key.into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
    async fn pg_reverse_receipt_and_later_consumption_guard() {
        let (pool, tenant, warehouse, sku, actor) = fixture().await;
        let repo = PgStockBillRepository::new(pool.clone());
        let bill = approved_receipt(
            &repo,
            tenant,
            warehouse,
            sku,
            "PI-REV-PG-001",
            100_000,
            2_000_000,
        )
        .await;
        execute(&repo, tenant, bill.id, "pg-rev-exec-1").await;
        let reversed = repo
            .reverse_execute(tenant, bill.id, actor, "pg-reverse-1")
            .await
            .unwrap();
        assert_eq!(reversed.status, StockBillStatus::Approved);
        assert_eq!(reversed.details[0].executed_quantity, Qty4::ZERO);
        let stock: (
            rust_decimal::Decimal,
            rust_decimal::Decimal,
            rust_decimal::Decimal,
        ) = sqlx::query_as(
            "SELECT qty,avg_cost,total_amount FROM stocks WHERE tenant_id=$1 AND sku_id=$2",
        )
        .bind(tenant.as_uuid())
        .bind(sku.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(Qty4::from_decimal(stock.0).unwrap().raw(), 0);
        assert_eq!(Money4::from_decimal(stock.2).unwrap().raw(), 0);
        let replay = repo
            .reverse_execute(tenant, bill.id, actor, "pg-reverse-1")
            .await
            .unwrap();
        assert_eq!(replay.version, reversed.version);

        let receipt = approved_receipt(
            &repo,
            tenant,
            warehouse,
            sku,
            "PI-REV-PG-002",
            100_000,
            2_000_000,
        )
        .await;
        execute(&repo, tenant, receipt.id, "pg-rev-exec-2").await;
        let mut detail = StockBillDetail::new(
            tenant,
            StockBillId::new(),
            1,
            sku,
            None,
            Qty4::from_raw(10_000),
            None,
        )
        .unwrap();
        detail.cost_amount = None;
        let mut out = StockBill::new(
            tenant,
            StockBillType::OtherOut,
            "OO-REV-PG-001",
            Some(warehouse),
            None,
            vec![detail],
        )
        .unwrap();
        repo.create(&out, "pg-rev-out-create").await.unwrap();
        out.transition(StockBillStatus::Submitted).unwrap();
        let saved = repo.save_status(&out, "pg-rev-out-submit").await.unwrap();
        out.version = saved.version;
        out.transition(StockBillStatus::Approved).unwrap();
        let saved = repo.save_status(&out, "pg-rev-out-approve").await.unwrap();
        out.version = saved.version;
        execute(&repo, tenant, out.id, "pg-rev-out-exec").await;
        let error = repo
            .reverse_execute(tenant, receipt.id, actor, "pg-rev-blocked")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("后续库存消耗"), "{error}");
        pool.close().await;
    }
}
