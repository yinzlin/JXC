#![cfg(any(feature = "sqlite", feature = "postgres"))]

#[cfg(feature = "sqlite")]
mod sqlite_tests {
    use jxc_application::{
        AccountingPeriodRepository, ChangeAccountingPeriod, ExecuteStockBill, Migrator,
        StockBillRepository,
    };
    use jxc_domain::*;
    use jxc_infrastructure::{
        SqliteAccountingPeriodRepository, SqliteMigrator, SqliteStockBillRepository,
    };
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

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
        let user = UserId::new();
        let unit = UnitId::new();
        let goods = Goods::new(
            tenant,
            "G-PERIOD",
            "期间商品",
            None,
            "个",
            None,
            GoodsFlags::default(),
        )
        .unwrap();
        let warehouse = Warehouse::new(tenant, "W-PERIOD".into(), "期间仓".into(), None).unwrap();
        let sku = Sku::new(
            tenant,
            goods.id,
            "SKU-PERIOD",
            "个",
            Rate6::from_raw(1_000_000),
            None,
            None,
        )
        .unwrap();
        sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'期间测试')")
            .bind(tenant.to_string())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'period-admin','x','期间管理员','admin',1)",
        )
        .bind(user.to_string())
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
         VALUES (?1,?2,'G-PERIOD','期间商品',?3)",
        )
        .bind(goods.id.to_string())
        .bind(tenant.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-PERIOD','期间仓')",
        )
        .bind(warehouse.id.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) \
         VALUES (?1,?2,?3,'SKU-PERIOD',?4,1000000)",
        )
        .bind(sku.id.to_string())
        .bind(tenant.to_string())
        .bind(goods.id.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
        (pool, tenant, warehouse.id, sku.id, user)
    }

    fn purchase_bill(
        tenant: TenantId,
        warehouse: WarehouseId,
        sku: SkuId,
        bill_no: &str,
    ) -> StockBill {
        let detail = StockBillDetail::new(
            tenant,
            StockBillId::new(),
            1,
            sku,
            None,
            Qty4::from_raw(10_000),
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

    fn change(period: &str, user: UserId, reason: &str) -> jxc_application::ChangeAccountingPeriod {
        ChangeAccountingPeriod {
            period: period.into(),
            actor_id: user,
            reason: Some(reason.into()),
        }
    }

    #[tokio::test]
    async fn close_is_idempotent_and_reopen_keeps_audit_history() {
        let (pool, tenant, _, _, user) = fixture().await;
        let repo = SqliteAccountingPeriodRepository::new(pool.clone());

        let closed = repo
            .close(tenant, change("2026-11", user, "月结"))
            .await
            .unwrap();
        assert_eq!(
            closed.status,
            jxc_application::AccountingPeriodStatus::Closed
        );
        assert!(closed.changed);
        assert!(closed.closed_at.is_some());
        assert_eq!(closed.closed_by, Some(user));

        let replay = repo
            .close(tenant, change("2026-11", user, "重复结账"))
            .await
            .unwrap();
        assert!(!replay.changed, "重复结账不更新期间、不新增审计");

        let reopened = repo
            .reopen(tenant, change("2026-11", user, "补录采购单"))
            .await
            .unwrap();
        assert_eq!(
            reopened.status,
            jxc_application::AccountingPeriodStatus::Open
        );
        assert!(reopened.changed);
        assert!(reopened.closed_at.is_none());
        assert!(reopened.closed_by.is_none());

        let replay = repo
            .reopen(tenant, change("2026-11", user, "重复反结账"))
            .await
            .unwrap();
        assert!(!replay.changed);

        let actions: Vec<(String, String)> = sqlx::query_as(
            "SELECT action,reason FROM accounting_period_audits \
         WHERE tenant_id=?1 AND period='2026-11' ORDER BY created_at,rowid",
        )
        .bind(tenant.to_string())
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            actions,
            vec![
                ("close".to_string(), "月结".to_string()),
                ("reopen".to_string(), "补录采购单".to_string()),
            ]
        );

        let list = repo
            .list(tenant, Some("2026-11"), Some("2026-11"))
            .await
            .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].period, "2026-11");
    }

    #[tokio::test]
    async fn closed_period_rejects_create_and_status_changes_until_reopened() {
        let (pool, tenant, warehouse, sku, user) = fixture().await;
        let periods = SqliteAccountingPeriodRepository::new(pool.clone());
        let bills = SqliteStockBillRepository::new(pool.clone());

        // The fixture clock is current; fix the bill period explicitly so this
        // test does not depend on the system date.
        let mut bill = purchase_bill(tenant, warehouse, sku, "PI-PERIOD-001");
        bill.bill_date = chrono::Utc::now();
        let period = bill.bill_date.format("%Y-%m").to_string();
        bills.create(&bill, "period-create-0001").await.unwrap();

        periods
            .close(tenant, change(&period, user, "月结"))
            .await
            .unwrap();

        let mut submitted = bill.clone();
        submitted.transition(StockBillStatus::Submitted).unwrap();
        let error = bills
            .save_status(&submitted, "period-submit-0001")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("已结账"), "{error}");

        let mut second = purchase_bill(tenant, warehouse, sku, "PI-PERIOD-002");
        second.bill_date = bill.bill_date;
        let error = bills
            .create(&second, "period-create-0002")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("已结账"), "{error}");

        // Idempotent replay of an already accepted create remains readable.
        let replay = bills.create(&bill, "period-create-0001").await.unwrap();
        assert_eq!(replay.id, bill.id);

        periods
            .reopen(tenant, change(&period, user, "允许补单"))
            .await
            .unwrap();
        bills
            .save_status(&submitted, "period-submit-0001")
            .await
            .unwrap();
        assert_eq!(
            bills.find(tenant, bill.id).await.unwrap().unwrap().status,
            StockBillStatus::Submitted
        );

        // Approve and execute a fresh bill after reopening to prove the full
        // posting path is unlocked as well.
        let mut approved = submitted.clone();
        approved.version = 1;
        approved.transition(StockBillStatus::Approved).unwrap();
        bills
            .save_status(&approved, "period-approve-0001")
            .await
            .unwrap();
        bills
            .execute(
                tenant,
                ExecuteStockBill {
                    bill_id: bill.id,
                    lines: vec![],
                    idempotency_key: "period-execute-0001".into(),
                    release_expired: false,
                },
            )
            .await
            .unwrap();
        let stored = bills.find(tenant, bill.id).await.unwrap().unwrap();
        assert_eq!(stored.status, StockBillStatus::Closed);
    }
}

#[cfg(feature = "postgres")]
mod postgres_tests {
    #[path = "../support/mod.rs"]
    mod support;

    use jxc_application::{
        AccountingPeriodRepository, ChangeAccountingPeriod, ExecuteStockBill, Migrator,
        StockBillRepository,
    };
    use jxc_domain::*;
    use jxc_infrastructure::{PgAccountingPeriodRepository, PgMigrator, PgStockBillRepository};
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
            "G-PERIOD-PG",
            "PG期间商品",
            None,
            "个",
            None,
            GoodsFlags::default(),
        )
        .unwrap();
        let warehouse =
            Warehouse::new(tenant, "W-PERIOD-PG".into(), "PG期间仓".into(), None).unwrap();
        let sku = Sku::new(
            tenant,
            goods.id,
            "SKU-PERIOD-PG",
            "个",
            Rate6::from_raw(1_000_000),
            None,
            None,
        )
        .unwrap();
        sqlx::query("INSERT INTO tenants (id,name) VALUES ($1,'PG期间测试')")
            .bind(tenant.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
             VALUES ($1,$2,'period-admin','x','PG期间管理员','admin',true)",
        )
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
        sqlx::query(
            "INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) \
             VALUES ($1,$2,'G-PERIOD-PG','PG期间商品',$3)",
        )
        .bind(goods.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO warehouses (id,tenant_id,code,name) \
             VALUES ($1,$2,'W-PERIOD-PG','PG期间仓')",
        )
        .bind(warehouse.id.as_uuid())
        .bind(tenant.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) \
             VALUES ($1,$2,$3,'SKU-PERIOD-PG',$4,1000000)",
        )
        .bind(sku.id.as_uuid())
        .bind(tenant.as_uuid())
        .bind(goods.id.as_uuid())
        .bind(unit.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        (pool, tenant, warehouse.id, sku.id, user)
    }

    fn change(period: &str, user: UserId, reason: &str) -> ChangeAccountingPeriod {
        ChangeAccountingPeriod {
            period: period.into(),
            actor_id: user,
            reason: Some(reason.into()),
        }
    }

    fn purchase_bill(
        tenant: TenantId,
        warehouse: WarehouseId,
        sku: SkuId,
        bill_no: &str,
    ) -> StockBill {
        let detail = StockBillDetail::new(
            tenant,
            StockBillId::new(),
            1,
            sku,
            None,
            Qty4::from_raw(10_000),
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
    #[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
    async fn pg_period_close_reopen_and_bill_lock_match_sqlite() {
        let (pool, tenant, warehouse, sku, user) = fixture().await;
        let periods = PgAccountingPeriodRepository::new(pool.clone());
        let bills = PgStockBillRepository::new(pool.clone());

        let closed = periods
            .close(tenant, change("2026-11", user, "月结"))
            .await
            .unwrap();
        assert_eq!(
            closed.status,
            jxc_application::AccountingPeriodStatus::Closed
        );
        assert!(closed.changed);
        let replay = periods
            .close(tenant, change("2026-11", user, "重复"))
            .await
            .unwrap();
        assert!(!replay.changed);
        let reopened = periods
            .reopen(tenant, change("2026-11", user, "补录"))
            .await
            .unwrap();
        assert!(reopened.changed);
        assert_eq!(
            reopened.status,
            jxc_application::AccountingPeriodStatus::Open
        );
        let replay = periods
            .reopen(tenant, change("2026-11", user, "重复"))
            .await
            .unwrap();
        assert!(!replay.changed);
        let audit_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM accounting_period_audits WHERE tenant_id=$1")
                .bind(tenant.as_uuid())
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(audit_count, 2);

        let mut bill = purchase_bill(tenant, warehouse, sku, "PI-PERIOD-PG-001");
        bill.bill_date = chrono::Utc::now();
        let period = bill.bill_date.format("%Y-%m").to_string();
        bills.create(&bill, "pg-period-create-0001").await.unwrap();
        periods
            .close(tenant, change(&period, user, "关账"))
            .await
            .unwrap();
        let mut submitted = bill.clone();
        submitted.transition(StockBillStatus::Submitted).unwrap();
        let error = bills
            .save_status(&submitted, "pg-period-submit-0001")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("已结账"), "{error}");
        assert_eq!(
            bills
                .create(&bill, "pg-period-create-0001")
                .await
                .unwrap()
                .id,
            bill.id,
            "幂等创建重放不受期间锁影响"
        );
        periods
            .reopen(tenant, change(&period, user, "补单"))
            .await
            .unwrap();
        let saved = bills
            .save_status(&submitted, "pg-period-submit-0001")
            .await
            .unwrap();
        let mut approved = submitted;
        approved.version = saved.version;
        approved.transition(StockBillStatus::Approved).unwrap();
        let approved = bills
            .save_status(&approved, "pg-period-approve-0001")
            .await
            .unwrap();
        assert_eq!(approved.status, StockBillStatus::Approved);
        bills
            .execute(
                tenant,
                ExecuteStockBill {
                    bill_id: bill.id,
                    lines: vec![],
                    idempotency_key: "pg-period-execute-0001".into(),
                    release_expired: false,
                },
            )
            .await
            .unwrap();
        assert_eq!(
            bills.find(tenant, bill.id).await.unwrap().unwrap().status,
            StockBillStatus::Closed
        );
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
    async fn pg_cost_adjust_maps_type_and_changes_only_cost() {
        let (pool, tenant, warehouse, sku, _) = fixture().await;
        let bills = PgStockBillRepository::new(pool.clone());

        let mut purchase = purchase_bill(tenant, warehouse, sku, "PI-ADJ-PG-001");
        bills
            .create(&purchase, "pg-adj-purchase-create")
            .await
            .unwrap();
        purchase.transition(StockBillStatus::Submitted).unwrap();
        let saved = bills
            .save_status(&purchase, "pg-adj-purchase-submit")
            .await
            .unwrap();
        purchase.version = saved.version;
        purchase.transition(StockBillStatus::Approved).unwrap();
        let saved = bills
            .save_status(&purchase, "pg-adj-purchase-approve")
            .await
            .unwrap();
        purchase.version = saved.version;
        let purchased = bills
            .execute(
                tenant,
                ExecuteStockBill {
                    bill_id: purchase.id,
                    lines: vec![],
                    idempotency_key: "pg-adj-purchase-execute".into(),
                    release_expired: false,
                },
            )
            .await
            .unwrap();
        assert_eq!(purchased.status, StockBillStatus::Closed);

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
        let mut adjust = StockBill::new(
            tenant,
            StockBillType::CostAdjust,
            "CA-ADJ-PG-001",
            Some(warehouse),
            None,
            vec![detail],
        )
        .unwrap();
        let created = bills
            .create(&adjust, "pg-cost-adjust-create")
            .await
            .unwrap();
        assert_eq!(created.bill_type, StockBillType::CostAdjust);
        adjust.transition(StockBillStatus::Submitted).unwrap();
        let saved = bills
            .save_status(&adjust, "pg-cost-adjust-submit")
            .await
            .unwrap();
        adjust.version = saved.version;
        adjust.transition(StockBillStatus::Approved).unwrap();
        let saved = bills
            .save_status(&adjust, "pg-cost-adjust-approve")
            .await
            .unwrap();
        adjust.version = saved.version;
        let adjusted = bills
            .execute(
                tenant,
                ExecuteStockBill {
                    bill_id: adjust.id,
                    lines: vec![],
                    idempotency_key: "pg-cost-adjust-execute".into(),
                    release_expired: false,
                },
            )
            .await
            .unwrap();
        assert_eq!(adjusted.status, StockBillStatus::Closed);
        assert_eq!(adjusted.bill_type, StockBillType::CostAdjust);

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
        assert_eq!(Qty4::from_decimal(stock.0).unwrap().raw(), 10_000);
        assert_eq!(Price6::from_decimal(stock.1).unwrap().raw(), 3_600_000);
        assert_eq!(Money4::from_decimal(stock.2).unwrap().raw(), 36_000);

        let flow: (String, rust_decimal::Decimal) = sqlx::query_as(
            "SELECT direction,qty FROM stock_flows \
             WHERE tenant_id=$1 AND bill_id=$2 AND direction='adjust'",
        )
        .bind(tenant.as_uuid())
        .bind(adjust.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(flow.0, "adjust");
        assert_eq!(Qty4::from_decimal(flow.1).unwrap().raw(), 0);
        let execution_qty: rust_decimal::Decimal = sqlx::query_scalar(
            "SELECT qty FROM stock_bill_executions \
             WHERE tenant_id=$1 AND bill_id=$2 AND idempotency_key='pg-cost-adjust-execute'",
        )
        .bind(tenant.as_uuid())
        .bind(adjust.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(Qty4::from_decimal(execution_qty).unwrap().raw(), 0);
        pool.close().await;
    }
}
