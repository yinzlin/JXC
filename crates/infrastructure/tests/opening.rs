#[cfg(feature = "sqlite")]
mod sqlite {
    use std::collections::BTreeSet;

    use jxc_application::{Migrator, OpeningWritePort};
    use jxc_domain::*;
    use jxc_infrastructure::{SqliteMigrator, SqliteOpeningWriter, SqliteRepositories};
    use rust_decimal::Decimal;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use uuid::Uuid;

    struct Fixture {
        pool: sqlx::SqlitePool,
        tenant_id: TenantId,
        user_id: UserId,
        product: Product,
        warehouse: Warehouse,
        partner: Partner,
        sku_id: SkuId,
    }

    async fn fixture() -> Fixture {
        let options = SqliteConnectOptions::new()
            .in_memory(true)
            .foreign_keys(true)
            .busy_timeout(std::time::Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        SqliteMigrator(pool.clone()).migrate().await.unwrap();

        let tenant_id = TenantId::new();
        let user_id = UserId::new();
        sqlx::query("INSERT INTO tenants (id, name) VALUES (?1, '期初测试租户')")
            .bind(tenant_id.to_string())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO users (id, tenant_id, username, password_hash, display_name, role, active, created_at, updated_at) VALUES (?1,?2,'admin','unused','管理员','admin',1,datetime('now'),datetime('now'))",
        )
        .bind(user_id.to_string())
        .bind(tenant_id.to_string())
        .execute(&pool)
        .await
        .unwrap();

        let repositories = SqliteRepositories::new(pool.clone());
        let product = Product::new(
            tenant_id,
            "OPENING-SKU".into(),
            "期初商品".into(),
            None,
            "件".into(),
        )
        .unwrap();
        repositories
            .product_repository()
            .create(&product)
            .await
            .unwrap();
        let warehouse =
            Warehouse::new(tenant_id, "OPENING-WH".into(), "期初仓库".into(), None).unwrap();
        repositories
            .warehouse_repository()
            .create(&warehouse)
            .await
            .unwrap();
        let partner = Partner::new_with_roles_and_category(
            tenant_id,
            BTreeSet::from([PartnerRole::Customer, PartnerRole::Supplier]),
            "OPENING-P".into(),
            "期初往来单位".into(),
            None,
            None,
            None,
        )
        .unwrap();
        repositories
            .partner_repository()
            .create(&partner)
            .await
            .unwrap();

        let sku_id = bridge_product_to_sku(&pool, tenant_id, &product).await;

        Fixture {
            pool,
            tenant_id,
            user_id,
            product,
            warehouse,
            partner,
            sku_id,
        }
    }

    /// Insert units + goods + default sku + product_sku_bindings for a legacy product,
    /// since 0044 requires every opening product to be bridged to v2 SKUs.
    async fn bridge_product_to_sku(
        pool: &sqlx::SqlitePool,
        tenant_id: TenantId,
        product: &Product,
    ) -> SkuId {
        let goods_id = Uuid::now_v7().to_string();
        let sku_id = Uuid::now_v7().to_string();
        let sku_unit_id = Uuid::now_v7().to_string();
        let base_unit_id = product.base_unit_id.to_string();

        // goods using product's base unit
        sqlx::query(
            "INSERT INTO units (id, tenant_id, code, name, active) VALUES (?1,?2,'OPENING-UNIT','件',1)",
        )
        .bind(&base_unit_id)
        .bind(tenant_id.to_string())
        .execute(pool)
        .await
        .unwrap_or_default();

        sqlx::query(
            "INSERT INTO goods (id, tenant_id, goods_code, name, base_unit_id, active, created_at, updated_at) VALUES (?1,?2,'OPENING-GOODS','期初物料',?3,1,datetime('now'),datetime('now'))",
        )
        .bind(&goods_id)
        .bind(tenant_id.to_string())
        .bind(&base_unit_id)
        .execute(pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO skus (id, tenant_id, goods_id, sku_code, unit_id, conversion_rate, is_enabled, created_at, updated_at) VALUES (?1,?2,?3,'OPENING-SKU',?4,1000000,1,datetime('now'),datetime('now'))",
        )
        .bind(&sku_id)
        .bind(tenant_id.to_string())
        .bind(&goods_id)
        .bind(&base_unit_id)
        .execute(pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO sku_units (id, tenant_id, sku_id, name, factor_to_base, is_base, active, created_at, updated_at) VALUES (?1,?2,?3,'件',1000000,1,1,datetime('now'),datetime('now'))",
        )
        .bind(&sku_unit_id)
        .bind(tenant_id.to_string())
        .bind(&sku_id)
        .execute(pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO product_sku_bindings (tenant_id, product_id, sku_id, created_at) VALUES (?1,?2,?3,datetime('now'))",
        )
        .bind(tenant_id.to_string())
        .bind(product.id.to_string())
        .bind(&sku_id)
        .execute(pool)
        .await
        .unwrap();

        SkuId::from_uuid(Uuid::parse_str(&sku_id).unwrap())
    }

    fn initialization(fixture: &Fixture) -> OpeningInitialization {
        OpeningInitialization::new(
            fixture.tenant_id,
            chrono::Utc::now().date_naive(),
            fixture.user_id,
            Some("上线初始化".into()),
            vec![
                OpeningStockLine::new(
                    fixture.warehouse.id,
                    fixture.product.id,
                    Decimal::new(125, 1),
                    Decimal::new(240, 2),
                    Some("期初结存".into()),
                )
                .unwrap(),
            ],
            vec![
                OpeningBalanceLine::new(
                    OpeningBalanceKind::Receivable,
                    fixture.partner.id,
                    Decimal::from(1000),
                    None,
                )
                .unwrap(),
                OpeningBalanceLine::new(
                    OpeningBalanceKind::Payable,
                    fixture.partner.id,
                    Decimal::from(800),
                    None,
                )
                .unwrap(),
                OpeningBalanceLine::new(
                    OpeningBalanceKind::CustomerAdvance,
                    fixture.partner.id,
                    Decimal::from(100),
                    None,
                )
                .unwrap(),
                OpeningBalanceLine::new(
                    OpeningBalanceKind::SupplierAdvance,
                    fixture.partner.id,
                    Decimal::from(50),
                    None,
                )
                .unwrap(),
            ],
        )
        .unwrap()
    }

    #[tokio::test]
    async fn opening_initialization_persists_stock_and_replays_saved_aggregate() {
        let fixture = fixture().await;
        let writer = SqliteOpeningWriter::new(fixture.pool.clone());
        let repositories = SqliteRepositories::new(fixture.pool.clone());
        let request = initialization(&fixture);
        let saved = writer
            .initialize(&request, "opening-create-idempotency")
            .await
            .unwrap();
        assert_eq!(saved.id, request.id);

        let stored = repositories
            .opening_repository()
            .latest(fixture.tenant_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.id, request.id);
        assert_eq!(stored.stock_lines.len(), 1);
        assert_eq!(stored.balance_lines.len(), 4);
        assert_eq!(
            stored.stock_lines[0].total_cost().unwrap(),
            Decimal::from(30)
        );

        let quantity: String = sqlx::query_scalar(
            "SELECT quantity FROM stock_balances WHERE tenant_id=?1 AND warehouse_id=?2 AND product_id=?3",
        )
        .bind(fixture.tenant_id.to_string())
        .bind(fixture.warehouse.id.to_string())
        .bind(fixture.product.id.to_string())
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(quantity, "12.5");

        let movement: (String, String, String, Option<String>, String, String) = sqlx::query_as(
            "SELECT movement_type, quantity, unit_name_snapshot, unit_id, unit_factor, reference_type FROM stock_movements WHERE tenant_id=?1",
        )
        .bind(fixture.tenant_id.to_string())
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(movement.0, "adjustment_in");
        assert_eq!(movement.1, "12.5");
        assert_eq!(movement.2, "件");
        assert_eq!(movement.3, Some(fixture.product.base_unit_id.to_string()));
        assert_eq!(movement.4, "1");
        assert_eq!(movement.5, "opening_initialization");

        sqlx::query("UPDATE products SET active=0 WHERE id=?1")
            .bind(fixture.product.id.to_string())
            .execute(&fixture.pool)
            .await
            .unwrap();
        sqlx::query("UPDATE partners SET active=0 WHERE id=?1")
            .bind(fixture.partner.id.to_string())
            .execute(&fixture.pool)
            .await
            .unwrap();
        let replay_request = initialization(&fixture);
        let replay = writer
            .initialize(&replay_request, "opening-create-idempotency")
            .await
            .unwrap();
        assert_eq!(replay.id, saved.id);
        assert_eq!(replay.stock_lines[0].id, saved.stock_lines[0].id);
        let saved_advance = saved
            .balance_lines
            .iter()
            .find(|line| line.kind == OpeningBalanceKind::SupplierAdvance)
            .unwrap();
        let replay_advance = replay
            .balance_lines
            .iter()
            .find(|line| line.kind == OpeningBalanceKind::SupplierAdvance)
            .unwrap();
        assert_eq!(replay_advance.id, saved_advance.id);

        let duplicate = writer
            .initialize(&replay_request, "opening-create-different-key")
            .await
            .unwrap_err();
        assert!(matches!(duplicate, jxc_application::AppError::Conflict(_)));
        let counts: (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM opening_initializations), (SELECT COUNT(*) FROM opening_stock_lines), (SELECT COUNT(*) FROM opening_balance_lines), (SELECT COUNT(*) FROM stock_movements)",
        )
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(counts, (1, 1, 4, 1));
        fixture.pool.close().await;
    }

    #[tokio::test]
    async fn opening_initialization_rejects_invalid_references_without_partial_writes() {
        let fixture = fixture().await;
        let writer = SqliteOpeningWriter::new(fixture.pool.clone());
        let supplier = Partner::new(
            fixture.tenant_id,
            PartnerKind::Supplier,
            "SUPPLIER-ONLY".into(),
            "仅供应商".into(),
            None,
            None,
        )
        .unwrap();
        SqliteRepositories::new(fixture.pool.clone())
            .partner_repository()
            .create(&supplier)
            .await
            .unwrap();

        let mut request = initialization(&fixture);
        request.balance_lines[0].partner_id = supplier.id;
        assert!(
            writer
                .initialize(&request, "opening-invalid-role")
                .await
                .is_err()
        );

        let stock_only = OpeningInitialization::new(
            fixture.tenant_id,
            chrono::Utc::now().date_naive(),
            fixture.user_id,
            None,
            request.stock_lines,
            Vec::new(),
        )
        .unwrap();
        sqlx::query("UPDATE products SET track_inventory=0 WHERE id=?1")
            .bind(fixture.product.id.to_string())
            .execute(&fixture.pool)
            .await
            .unwrap();
        assert!(
            writer
                .initialize(&stock_only, "opening-no-stock")
                .await
                .is_err()
        );

        let counts: (i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM opening_initializations), (SELECT COUNT(*) FROM opening_stock_lines), (SELECT COUNT(*) FROM stock_balances), (SELECT COUNT(*) FROM stock_movements), (SELECT COUNT(*) FROM idempotency_records)",
        )
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(counts, (0, 0, 0, 0, 0));
        fixture.pool.close().await;
    }

    #[tokio::test]
    async fn opening_initialization_requires_an_empty_operational_tenant() {
        let fixture = fixture().await;
        let writer = SqliteOpeningWriter::new(fixture.pool.clone());
        sqlx::query(
            "INSERT INTO stock_balances (tenant_id, warehouse_id, product_id, quantity) VALUES (?1,?2,?3,'0')",
        )
        .bind(fixture.tenant_id.to_string())
        .bind(fixture.warehouse.id.to_string())
        .bind(fixture.product.id.to_string())
        .execute(&fixture.pool)
        .await
        .unwrap();
        let empty = OpeningInitialization::new(
            fixture.tenant_id,
            chrono::Utc::now().date_naive(),
            fixture.user_id,
            None,
            Vec::new(),
            Vec::new(),
        )
        .unwrap();
        assert!(
            writer
                .initialize(&empty, "opening-not-empty")
                .await
                .is_err()
        );

        sqlx::query("DELETE FROM stock_balances")
            .execute(&fixture.pool)
            .await
            .unwrap();
        writer
            .initialize(&empty, "opening-not-empty")
            .await
            .unwrap();
        let duplicate = writer
            .initialize(&empty, "opening-already-initialized")
            .await
            .unwrap_err();
        assert!(matches!(duplicate, jxc_application::AppError::Conflict(_)));
        assert!(
            SqliteRepositories::new(fixture.pool.clone())
                .opening_repository()
                .latest(fixture.tenant_id)
                .await
                .unwrap()
                .is_some()
        );
        fixture.pool.close().await;
    }

    #[tokio::test]
    async fn opening_initialization_writes_v2_stock_ledger_with_integer_fixed_point() {
        let fixture = fixture().await;
        let writer = SqliteOpeningWriter::new(fixture.pool.clone());
        let request = initialization(&fixture);
        writer
            .initialize(&request, "opening-v2-ledger-check")
            .await
            .unwrap();

        // fixture: qty=12.5 (×10^4 = 125000), unit_cost=2.40 (×10^6 = 2400000), amount=30 (×10^4 = 300000)
        let sku_id_str = fixture.sku_id.to_string();
        let tenant_str = fixture.tenant_id.to_string();
        let warehouse_str = fixture.warehouse.id.to_string();

        // stocks row
        let stock: (i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT qty, reserved_qty, avg_cost, total_amount, version FROM stocks WHERE tenant_id=?1 AND warehouse_id=?2 AND sku_id=?3",
        )
        .bind(&tenant_str)
        .bind(&warehouse_str)
        .bind(&sku_id_str)
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(stock.0, 125_000, "stocks.qty = 12.5 × 10^4");
        assert_eq!(stock.1, 0, "stocks.reserved_qty");
        assert_eq!(stock.2, 2_400_000, "stocks.avg_cost = 2.40 × 10^6");
        assert_eq!(stock.3, 300_000, "stocks.total_amount = 30 × 10^4");
        assert_eq!(stock.4, 0, "stocks.version starts at 0");

        // stock_flows row
        let flow: (String, String, String, i64, i64) = sqlx::query_as(
            "SELECT direction, movement_type, reference_type, qty, qty_after FROM stock_flows WHERE tenant_id=?1 AND sku_id=?2",
        )
        .bind(&tenant_str)
        .bind(&sku_id_str)
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(flow.0, "in");
        assert_eq!(flow.1, "opening_initialization");
        assert_eq!(flow.2, "opening_initialization");
        assert_eq!(flow.3, 125_000);
        assert_eq!(
            flow.4, 125_000,
            "qty_after matches qty since this is the opening"
        );

        // stock_cost_flows row
        let cost_flow: (String, String, i64, i64, i64, String, bool, bool) = sqlx::query_as(
            "SELECT direction, method, qty, unit_cost, amount, reversal_of, is_estimated, reversed FROM stock_cost_flows WHERE tenant_id=?1 AND sku_id=?2",
        )
        .bind(&tenant_str)
        .bind(&sku_id_str)
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(cost_flow.0, "in");
        assert_eq!(cost_flow.1, "moving_avg");
        assert_eq!(cost_flow.2, 125_000);
        assert_eq!(cost_flow.3, 2_400_000);
        assert_eq!(cost_flow.4, 300_000);
        assert_eq!(cost_flow.5, "", "reversal_of is NULL/empty for opening");
        assert!(!cost_flow.6, "is_estimated false");
        assert!(!cost_flow.7, "reversed false");

        // opening_stock_lines should carry resolved sku_id + INTEGER copies
        let line: (Option<String>, i64, i64) = sqlx::query_as(
            "SELECT sku_id, sku_qty, sku_unit_cost FROM opening_stock_lines WHERE tenant_id=?1",
        )
        .bind(&tenant_str)
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(line.0, Some(sku_id_str.clone()));
        assert_eq!(line.1, 125_000);
        assert_eq!(line.2, 2_400_000);

        fixture.pool.close().await;
    }

    #[tokio::test]
    async fn opening_initialization_persists_batch_and_expiry_dimensions() {
        let fixture = fixture().await;
        let writer = SqliteOpeningWriter::new(fixture.pool.clone());
        let expire_a = chrono::NaiveDate::parse_from_str("2027-01-31", "%Y-%m-%d").unwrap();
        let expire_b = chrono::NaiveDate::parse_from_str("2027-06-30", "%Y-%m-%d").unwrap();
        let warehouse_b = Warehouse::new(
            fixture.tenant_id,
            "OPENING-WH-B".into(),
            "期初仓库B".into(),
            None,
        )
        .unwrap();
        SqliteRepositories::new(fixture.pool.clone())
            .warehouse_repository()
            .create(&warehouse_b)
            .await
            .unwrap();
        let request = OpeningInitialization::new(
            fixture.tenant_id,
            chrono::Utc::now().date_naive(),
            fixture.user_id,
            None,
            vec![
                OpeningStockLine::new_with_dimensions(
                    fixture.warehouse.id,
                    fixture.product.id,
                    Some(fixture.sku_id),
                    "BATCH-A".into(),
                    Some(expire_a),
                    Decimal::from(4),
                    Decimal::new(200, 2),
                    None,
                )
                .unwrap(),
                OpeningStockLine::new_with_dimensions(
                    fixture.warehouse.id,
                    fixture.product.id,
                    None,
                    "BATCH-B".into(),
                    Some(expire_b),
                    Decimal::from(6),
                    Decimal::new(250, 2),
                    None,
                )
                .unwrap(),
                OpeningStockLine::new_with_dimensions(
                    warehouse_b.id,
                    fixture.product.id,
                    None,
                    String::new(),
                    None,
                    Decimal::from(2),
                    Decimal::ONE,
                    None,
                )
                .unwrap(),
            ],
            Vec::new(),
        )
        .unwrap();
        writer
            .initialize(&request, "opening-batch-expiry-check")
            .await
            .unwrap();

        let tenant = fixture.tenant_id.to_string();
        let warehouse = fixture.warehouse.id.to_string();
        let sku = fixture.sku_id.to_string();
        let rows: Vec<(String, Option<String>, i64)> = sqlx::query_as(
            "SELECT batch_no, expire_date, qty FROM stocks \
             WHERE tenant_id=?1 AND warehouse_id=?2 AND sku_id=?3 ORDER BY batch_no",
        )
        .bind(&tenant)
        .bind(&warehouse)
        .bind(&sku)
        .fetch_all(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(
            rows,
            vec![
                ("BATCH-A".into(), Some("2027-01-31".into()), 40_000),
                ("BATCH-B".into(), Some("2027-06-30".into()), 60_000),
            ]
        );

        let flows: Vec<(String, String)> = sqlx::query_as(
            "SELECT batch_no, method FROM stock_cost_flows \
             WHERE tenant_id=?1 AND sku_id=?2 ORDER BY batch_no",
        )
        .bind(&tenant)
        .bind(&sku)
        .fetch_all(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(
            flows,
            vec![
                (String::new(), "moving_avg".into()),
                ("BATCH-A".into(), "moving_avg".into()),
                ("BATCH-B".into(), "moving_avg".into()),
            ]
        );

        let cross_warehouse: (String, Option<String>, i64) = sqlx::query_as(
            "SELECT batch_no, expire_date, qty FROM stocks \
             WHERE tenant_id=?1 AND warehouse_id=?2 AND sku_id=?3",
        )
        .bind(&tenant)
        .bind(warehouse_b.id.to_string())
        .bind(&sku)
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(cross_warehouse, (String::new(), None, 20_000));

        let saved = SqliteRepositories::new(fixture.pool.clone())
            .opening_repository()
            .latest(fixture.tenant_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved.stock_lines.len(), 3);
        assert_eq!(saved.stock_lines[0].sku_id, Some(fixture.sku_id));
        assert_eq!(saved.stock_lines[1].sku_id, Some(fixture.sku_id));
        assert_eq!(saved.stock_lines[2].sku_id, Some(fixture.sku_id));
        assert_eq!(saved.stock_lines[0].batch_no, "BATCH-A");
        assert_eq!(saved.stock_lines[1].expire_date, Some(expire_b));
        assert_eq!(saved.stock_lines[2].batch_no, "");
        assert_eq!(saved.stock_lines[2].expire_date, None);
        fixture.pool.close().await;
    }

    #[tokio::test]
    async fn opening_initialization_survives_concurrent_replays_with_same_aggregate() {
        // Two parallel calls with the same idempotency key must both succeed
        // and return the same OpeningInitialization aggregate — opening is
        // idempotent across concurrent callers.
        let fixture = fixture().await;
        let request = initialization(&fixture);

        let key = "opening-concurrent-replay";
        let pool_a = fixture.pool.clone();
        let pool_b = fixture.pool.clone();
        let writer_a = SqliteOpeningWriter::new(pool_a);
        let writer_b = SqliteOpeningWriter::new(pool_b);
        let req_a = request.clone();
        let req_b = request.clone();

        let (a, b) = tokio::join!(
            writer_a.initialize(&req_a, key),
            writer_b.initialize(&req_b, key),
        );
        let a = a.unwrap();
        let b = b.unwrap();
        assert_eq!(a.id, b.id, "replays return same aggregate");
        assert_eq!(a.stock_lines.len(), 1);
        assert_eq!(b.stock_lines.len(), 1);
        let cnt: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM opening_initializations WHERE tenant_id=?1")
                .bind(fixture.tenant_id.to_string())
                .fetch_one(&fixture.pool)
                .await
                .unwrap();
        assert_eq!(cnt, 1, "only one row is inserted");
        let sku_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stocks")
            .fetch_one(&fixture.pool)
            .await
            .unwrap();
        assert_eq!(sku_cnt, 1, "only one stocks row");
        fixture.pool.close().await;
    }

    #[tokio::test]
    async fn opening_then_outbound_uses_moving_avg_cost_continuously() {
        // After opening seeds stocks with INTEGER fixed-point, a subsequent
        // SalesShipmentOut must consume qty at the current avg_cost (opening
        // value) — this is the cost continuity guarantee from Task 8A/8B.
        use jxc_application::{ExecuteStockBill, StockBillRepository};
        use jxc_infrastructure::SqliteStockBillRepository;

        let fixture = fixture().await;
        let writer = SqliteOpeningWriter::new(fixture.pool.clone());
        let opening = initialization(&fixture);
        writer
            .initialize(&opening, "opening-cost-continuity")
            .await
            .unwrap();

        // Verify pre-condition: stocks row has opening INTEGER values
        let sku_id_str = fixture.sku_id.to_string();
        let tenant_str = fixture.tenant_id.to_string();
        let pre_qty_avg: (i64, i64) =
            sqlx::query_as("SELECT qty, avg_cost FROM stocks WHERE tenant_id=?1 AND sku_id=?2")
                .bind(&tenant_str)
                .bind(&sku_id_str)
                .fetch_one(&fixture.pool)
                .await
                .unwrap();
        assert_eq!(pre_qty_avg.0, 125_000, "期初 qty");
        assert_eq!(pre_qty_avg.1, 2_400_000, "期初 avg_cost（2.40×10^6）");

        // Build and execute a SalesShipmentOut for 4.0 (40000 INTEGER qty)
        let repo = SqliteStockBillRepository::new(fixture.pool.clone());
        let detail = StockBillDetail::new(
            fixture.tenant_id,
            StockBillId::new(),
            1,
            fixture.sku_id,
            None,
            Qty4::from_raw(40_000),
            Some(Price6::from_raw(2_400_000)),
        )
        .unwrap();
        let mut bill = StockBill::new(
            fixture.tenant_id,
            StockBillType::SaleOut,
            "SS-OUT-001".to_string(),
            Some(fixture.warehouse.id),
            None,
            vec![detail],
        )
        .unwrap();
        repo.create(&bill, "bill-create-ss").await.unwrap();
        bill.transition(StockBillStatus::Submitted).unwrap();
        repo.save_status(&bill, "bill-submit-ss").await.unwrap();
        bill.version += 1;
        bill.transition(StockBillStatus::Approved).unwrap();
        repo.save_status(&bill, "bill-approve-ss").await.unwrap();

        repo.execute(
            fixture.tenant_id,
            ExecuteStockBill {
                bill_id: bill.id,
                lines: vec![],
                idempotency_key: "bill-execute-ss".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();

        // After execute: qty reduced by 40000, avg_cost still 2_400_000
        let post_qty_avg: (i64, i64, i64) = sqlx::query_as(
            "SELECT qty, avg_cost, total_amount FROM stocks WHERE tenant_id=?1 AND sku_id=?2",
        )
        .bind(&tenant_str)
        .bind(&sku_id_str)
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(post_qty_avg.0, 85_000, "出库后剩余 qty = 125000 - 40000");
        assert_eq!(post_qty_avg.1, 2_400_000, "avg_cost 保持期初均价 2.40");
        // total_amount: qty(4dp) × avg_cost(6dp) = 10dp, divide by 10^6 to get 4dp amount
        assert_eq!(
            post_qty_avg.2,
            (85_000_i64 * 2_400_000) / 1_000_000,
            "total_amount = (qty × avg_cost) / 10^6 → 4dp"
        );

        // Verify stock_flows: two rows now (opening 'in' + shipment 'out')
        let flow_cnt: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM stock_flows WHERE tenant_id=?1 AND sku_id=?2")
                .bind(&tenant_str)
                .bind(&sku_id_str)
                .fetch_one(&fixture.pool)
                .await
                .unwrap();
        assert_eq!(flow_cnt, 2, "期初 'in' + 出库 'out' = 2 条流水");

        // Verify outbound stock_cost_flow qty_at_source_cost
        let out_cost: (String, i64, i64) = sqlx::query_as(
            "SELECT direction, qty, unit_cost FROM stock_cost_flows WHERE tenant_id=?1 AND sku_id=?2 AND direction='out'",
        )
        .bind(&tenant_str)
        .bind(&sku_id_str)
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(out_cost.0, "out");
        assert_eq!(out_cost.1, 40_000);
        assert_eq!(out_cost.2, 2_400_000, "出库成本 = 期初均价（移动平均）");

        fixture.pool.close().await;
    }

    #[tokio::test]
    async fn cost_adjust_changes_avg_cost_without_moving_quantity() {
        use jxc_application::{ExecuteStockBill, StockBillRepository};
        use jxc_infrastructure::SqliteStockBillRepository;

        let fixture = fixture().await;
        let writer = SqliteOpeningWriter::new(fixture.pool.clone());
        writer
            .initialize(&initialization(&fixture), "opening-before-adjust")
            .await
            .unwrap();

        let tenant_str = fixture.tenant_id.to_string();
        let sku_str = fixture.sku_id.to_string();

        // Before: qty=12.5 (125000), avg_cost=2.40 (2400000), amount=30 (300000)
        let before: (i64, i64, i64) = sqlx::query_as(
            "SELECT qty, avg_cost, total_amount FROM stocks WHERE tenant_id=?1 AND sku_id=?2",
        )
        .bind(&tenant_str)
        .bind(&sku_str)
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(before, (125_000, 2_400_000, 300_000));

        // CostAdjust: target new avg_cost = 3.60 (3600000); nominal qty 1.
        let repo = SqliteStockBillRepository::new(fixture.pool.clone());
        let detail = StockBillDetail::new(
            fixture.tenant_id,
            StockBillId::new(),
            1,
            fixture.sku_id,
            None,
            Qty4::from_raw(10_000),
            Some(Price6::from_raw(3_600_000)),
        )
        .unwrap();
        let mut bill = StockBill::new(
            fixture.tenant_id,
            StockBillType::CostAdjust,
            "CA-001".to_string(),
            Some(fixture.warehouse.id),
            None,
            vec![detail],
        )
        .unwrap();
        repo.create(&bill, "ca-create").await.unwrap();
        bill.transition(StockBillStatus::Submitted).unwrap();
        repo.save_status(&bill, "ca-submit").await.unwrap();
        bill.version += 1;
        bill.transition(StockBillStatus::Approved).unwrap();
        repo.save_status(&bill, "ca-approve").await.unwrap();

        repo.execute(
            fixture.tenant_id,
            ExecuteStockBill {
                bill_id: bill.id,
                lines: vec![],
                idempotency_key: "ca-execute".into(),
                release_expired: false,
            },
        )
        .await
        .unwrap();

        let after: (i64, i64, i64) = sqlx::query_as(
            "SELECT qty, avg_cost, total_amount FROM stocks WHERE tenant_id=?1 AND sku_id=?2",
        )
        .bind(&tenant_str)
        .bind(&sku_str)
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(after.0, 125_000, "数量不变");
        assert_eq!(after.1, 3_600_000, "均价调整为 3.60");
        assert_eq!(after.2, 450_000, "total = 12.5 × 3.60 = 45.00");

        // stock_flows records direction='adjust' with qty=0
        let flow: (String, i64) = sqlx::query_as(
            "SELECT direction, qty FROM stock_flows WHERE tenant_id=?1 AND sku_id=?2 AND direction='adjust'",
        )
        .bind(&tenant_str)
        .bind(&sku_str)
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(flow.0, "adjust");
        assert_eq!(flow.1, 0, "调整流水不移动数量");

        fixture.pool.close().await;
    }
}

#[cfg(feature = "postgres")]
mod postgres {
    use std::collections::BTreeSet;

    #[path = "../support/mod.rs"]
    mod support;

    use jxc_application::OpeningWritePort;
    use jxc_domain::*;
    use jxc_infrastructure::{PgOpeningWriter, PgRepositories};
    use rust_decimal::Decimal;
    use sqlx::PgPool;
    use uuid::Uuid;

    fn database_url() -> String {
        support::postgres_test_database_url("JXC_INFRA_TEST_DATABASE_URL")
    }

    async fn bridge_product_to_sku_pg(
        pool: &PgPool,
        tenant_id: TenantId,
        product: &Product,
    ) -> SkuId {
        let goods_id = Uuid::now_v7();
        let sku_id = Uuid::now_v7();
        let base_unit_id = product.base_unit_id.as_uuid();

        sqlx::query(
            "INSERT INTO units (id, tenant_id, code, name, active) VALUES ($1,$2,'OPENING-UNIT','件',true) ON CONFLICT DO NOTHING",
        )
        .bind(base_unit_id)
        .bind(tenant_id.as_uuid())
        .execute(pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO goods (id, tenant_id, goods_code, name, base_unit_id, active, created_at, updated_at) VALUES ($1,$2,'OPENING-GOODS','期初物料',$3,true,now(),now())",
        )
        .bind(goods_id)
        .bind(tenant_id.as_uuid())
        .bind(base_unit_id)
        .execute(pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO skus (id, tenant_id, goods_id, sku_code, unit_id, conversion_rate, is_enabled, created_at, updated_at) VALUES ($1,$2,$3,'OPENING-SKU',$4,1000000,true,now(),now())",
        )
        .bind(sku_id)
        .bind(tenant_id.as_uuid())
        .bind(goods_id)
        .bind(base_unit_id)
        .execute(pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO sku_units (id, tenant_id, sku_id, name, factor_to_base, is_base, active, created_at, updated_at) VALUES ($1,$2,$3,'件',1,true,true,now(),now())",
        )
        .bind(Uuid::now_v7())
        .bind(tenant_id.as_uuid())
        .bind(sku_id)
        .execute(pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO product_sku_bindings (tenant_id, product_id, sku_id, created_at) VALUES ($1,$2,$3,now())",
        )
        .bind(tenant_id.as_uuid())
        .bind(product.id.as_uuid())
        .bind(sku_id)
        .execute(pool)
        .await
        .unwrap();
        SkuId::from_uuid(sku_id)
    }

    #[tokio::test]
    #[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
    async fn postgres_opening_initialization_is_atomic_and_idempotent() {
        let pool = PgPool::connect(&database_url()).await.unwrap();
        sqlx::query("DROP SCHEMA IF EXISTS public CASCADE")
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

        let tenant_id = TenantId::new();
        let user_id = UserId::new();
        sqlx::query("INSERT INTO tenants (id, name) VALUES ($1, '期初测试租户')")
            .bind(tenant_id.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO users (id, tenant_id, username, password_hash, display_name, role, active) VALUES ($1,$2,'admin','unused','管理员','admin',true)",
        )
        .bind(user_id.as_uuid())
        .bind(tenant_id.as_uuid())
        .execute(&pool)
        .await
            .unwrap();

        let repositories = PgRepositories::new(pool.clone());
        let product = Product::new(
            tenant_id,
            "OPENING-SKU".into(),
            "期初商品".into(),
            None,
            "件".into(),
        )
        .unwrap();
        repositories
            .product_repository()
            .create(&product)
            .await
            .unwrap();
        let warehouse =
            Warehouse::new(tenant_id, "OPENING-WH".into(), "期初仓库".into(), None).unwrap();
        repositories
            .warehouse_repository()
            .create(&warehouse)
            .await
            .unwrap();
        let partner = Partner::new_with_roles_and_category(
            tenant_id,
            BTreeSet::from([PartnerRole::Customer, PartnerRole::Supplier]),
            "OPENING-P".into(),
            "期初往来单位".into(),
            None,
            None,
            None,
        )
        .unwrap();
        repositories
            .partner_repository()
            .create(&partner)
            .await
            .unwrap();

        let sku_id = bridge_product_to_sku_pg(&pool, tenant_id, &product).await;

        let request = OpeningInitialization::new(
            tenant_id,
            chrono::Utc::now().date_naive(),
            user_id,
            None,
            vec![
                OpeningStockLine::new(
                    warehouse.id,
                    product.id,
                    Decimal::from(10),
                    Decimal::new(250, 2),
                    None,
                )
                .unwrap(),
            ],
            vec![
                OpeningBalanceLine::new(
                    OpeningBalanceKind::Receivable,
                    partner.id,
                    Decimal::from(100),
                    None,
                )
                .unwrap(),
            ],
        )
        .unwrap();
        let writer = PgOpeningWriter::new(pool.clone());
        let saved = writer
            .initialize(&request, "postgres-opening-idempotency")
            .await
            .unwrap();
        let replay_request = OpeningInitialization::new(
            tenant_id,
            request.initialization_date,
            user_id,
            None,
            request.stock_lines.clone(),
            request.balance_lines.clone(),
        )
        .unwrap();
        sqlx::query("UPDATE products SET active=false WHERE id=$1")
            .bind(product.id.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        let replay = writer
            .initialize(&replay_request, "postgres-opening-idempotency")
            .await
            .unwrap();
        assert_eq!(replay.id, saved.id);
        assert_eq!(replay.stock_lines[0].id, saved.stock_lines[0].id);
        assert!(matches!(
            writer
                .initialize(&replay_request, "postgres-opening-duplicate")
                .await,
            Err(jxc_application::AppError::Conflict(_))
        ));

        let stored = repositories
            .opening_repository()
            .latest(tenant_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.balance_lines.len(), 1);
        let movement: (String, String, String) = sqlx::query_as(
            "SELECT movement_type, unit_name_snapshot, reference_type FROM stock_movements WHERE tenant_id=$1",
        )
        .bind(tenant_id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            movement,
            (
                "adjustment_in".into(),
                "件".into(),
                "opening_initialization".into()
            )
        );

        let stock: (Decimal, Decimal, Decimal, i32, String) = sqlx::query_as(
            "SELECT qty, avg_cost, total_amount, version, batch_no FROM stocks \
             WHERE tenant_id=$1 AND sku_id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(sku_id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(stock.0, Decimal::from(100_000));
        assert_eq!(stock.1, Decimal::from(2_500_000));
        assert_eq!(stock.2, Decimal::from(250_000));
        assert_eq!(stock.3, 0);
        assert_eq!(stock.4, "");

        let cost_flow: (Decimal, Decimal, Decimal, String, String) = sqlx::query_as(
            "SELECT qty, unit_cost, amount, method, batch_no FROM stock_cost_flows \
             WHERE tenant_id=$1 AND sku_id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(sku_id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(cost_flow.0, Decimal::from(100_000));
        assert_eq!(cost_flow.1, Decimal::from(2_500_000));
        assert_eq!(cost_flow.2, Decimal::from(250_000));
        assert_eq!(cost_flow.3, "moving_avg");
        assert_eq!(cost_flow.4, "");

        pool.close().await;
    }
}
