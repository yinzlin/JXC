use std::{sync::Arc, time::Duration};

use anyhow::Result;
use jxc_application::{
    AccountingPeriodService, AdminBootstrap, AppError, AttributeService, AuthService, BomService,
    CatalogService, CostingMethodChangeService, DatabaseHealth, DefaultDocumentNumberGenerator,
    DefaultPriceStrategy, DocumentNumberGenerator, ExpiryNotificationRepository,
    ExpiryNotificationService, ExternalMappingService, FoundationService, GoodsService,
    ImportBatchService, InventoryService, MasterDataAuditService, MasterDataService,
    MonthEndClosingService, OpeningService, OutboxDispatcher, OutboxRepository, PasswordHasher,
    PriceListService, PriceStrategy, PriceStrategyService, PurchaseService, RateLimitStore,
    ReconciliationInspectionService, SalesService, ScaleService, SerialNumberService,
    StockBillService, StockQueryService, StockReservationService,
};
use jxc_domain::*;
use jxc_infrastructure::Argon2PasswordHasher;
use jxc_sample_industry::SalesShippedTracingHandler;
use tracing::info;

use crate::{
    config::{Config, Profile, RateLimitMode},
    rate_limit::{LocalRateLimitStore, RateLimiter},
    state::AppState,
};

pub async fn build(config: &Config) -> Result<Option<AppState>> {
    config.validate()?;
    match config.profile {
        Profile::Server => {
            #[cfg(feature = "postgres")]
            {
                build_postgres(config).await
            }
            #[cfg(not(feature = "postgres"))]
            {
                let _ = config;
                anyhow::bail!("当前构建未启用 postgres feature，无法启动 server 形态")
            }
        }
        Profile::WindowsSingle => {
            #[cfg(feature = "sqlite")]
            {
                build_sqlite(config).await
            }
            #[cfg(not(feature = "sqlite"))]
            {
                let _ = config;
                anyhow::bail!("当前构建未启用 sqlite feature，无法启动 windows-single 形态")
            }
        }
    }
}

#[cfg(feature = "postgres")]
async fn build_postgres(config: &Config) -> Result<Option<AppState>> {
    use jxc_infrastructure::{
        PgAdminBootstrap, PgCatalogWriter, PgDatabase, PgExpiryNotificationRepository,
        PgFoundationWriter, PgInventoryWriter, PgMasterDataWriter, PgMigrator, PgOpeningWriter,
        PgOutboxRepository, PgPurchaseOrderWriter, PgRepositories, PgSalesOrderWriter,
        PgSkuGenerator,
    };

    let database_url = config
        .database_url
        .as_deref()
        .expect("server profile validated database_url");
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(config.database_max_connections)
        .acquire_timeout(Duration::from_secs(5))
        .connect(database_url)
        .await
        .map_err(|error| AppError::infrastructure(format!("无法连接 PostgreSQL: {error}")))?;
    jxc_infrastructure::generation::ensure_postgres_generation(&pool).await?;
    run_migrations(Arc::new(PgMigrator(pool.clone())), config).await?;
    if config.migrate_only {
        return Ok(None);
    }

    let repositories = Arc::new(PgRepositories::new(pool.clone()));
    let password_hasher: Arc<dyn PasswordHasher> = Arc::new(Argon2PasswordHasher);
    bootstrap_admin(
        config,
        &PgAdminBootstrap(pool.clone()),
        password_hasher.as_ref(),
    )
    .await?;

    let sku_gen: Arc<dyn jxc_domain::SkuGenerator> = Arc::new(PgSkuGenerator::new(pool.clone()));

    let state = assemble_state(
        config,
        RepositoryHandles::from_pg(&repositories),
        WriterHandles {
            master_data: Arc::new(PgMasterDataWriter::new(pool.clone())),
            catalog: Arc::new(PgCatalogWriter::new(pool.clone())),
            purchase: Arc::new(PgPurchaseOrderWriter::new(pool.clone())),
            sales: Arc::new(PgSalesOrderWriter::new(pool.clone())),
            inventory: Arc::new(PgInventoryWriter::new(pool.clone())),
            foundation: Arc::new(PgFoundationWriter::new(pool.clone())),
            opening: Arc::new(PgOpeningWriter::new(pool.clone())),
            scale: Arc::new(jxc_infrastructure::PgScaleStore::new(pool.clone())),
            price_strategy: Arc::new(jxc_infrastructure::PgPriceStrategyWriter::new(pool.clone())),
        },
        Arc::new(PgDatabase(pool.clone())),
        build_rate_limiter(config).await,
        sku_gen,
    )
    .await;
    spawn_outbox(
        PgOutboxRepository::new(pool.clone()),
        Arc::new(PgExpiryNotificationRepository::new(pool)),
    );
    Ok(Some(state))
}

#[cfg(feature = "sqlite")]
async fn build_sqlite(config: &Config) -> Result<Option<AppState>> {
    use jxc_infrastructure::{
        SqliteAdminBootstrap, SqliteCatalogWriter, SqliteDatabase,
        SqliteExpiryNotificationRepository, SqliteFoundationWriter, SqliteInventoryWriter,
        SqliteMasterDataWriter, SqliteMigrator, SqliteOpeningWriter, SqliteOutboxRepository,
        SqlitePurchaseOrderWriter, SqliteRepositories, SqliteSalesOrderWriter, SqliteSkuGenerator,
    };
    use sqlx::sqlite::{
        SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous,
    };

    let path = config
        .sqlite_path
        .as_ref()
        .expect("windows-single profile validated sqlite_path");
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent).map_err(|error| {
            AppError::infrastructure(format!("无法创建 SQLite 数据目录: {error}"))
        })?;
    }
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(10));
    let pool = SqlitePoolOptions::new()
        .max_connections(config.database_max_connections.max(1))
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(options)
        .await
        .map_err(|error| AppError::infrastructure(format!("无法打开 SQLite: {error}")))?;
    jxc_infrastructure::generation::ensure_sqlite_generation(&pool).await?;
    run_migrations(Arc::new(SqliteMigrator(pool.clone())), config).await?;
    if config.migrate_only {
        return Ok(None);
    }

    let repositories = Arc::new(SqliteRepositories::new(pool.clone()));
    let password_hasher: Arc<dyn PasswordHasher> = Arc::new(Argon2PasswordHasher);
    bootstrap_admin(
        config,
        &SqliteAdminBootstrap(pool.clone()),
        password_hasher.as_ref(),
    )
    .await?;

    let sku_gen: Arc<dyn jxc_domain::SkuGenerator> =
        Arc::new(SqliteSkuGenerator::new(pool.clone()));

    let state = assemble_state(
        config,
        RepositoryHandles::from_sqlite(&repositories),
        WriterHandles {
            master_data: Arc::new(SqliteMasterDataWriter::new(pool.clone())),
            catalog: Arc::new(SqliteCatalogWriter::new(pool.clone())),
            purchase: Arc::new(SqlitePurchaseOrderWriter::new(pool.clone())),
            sales: Arc::new(SqliteSalesOrderWriter::new(pool.clone())),
            inventory: Arc::new(SqliteInventoryWriter::new(pool.clone())),
            foundation: Arc::new(SqliteFoundationWriter::new(pool.clone())),
            opening: Arc::new(SqliteOpeningWriter::new(pool.clone())),
            scale: Arc::new(jxc_infrastructure::SqliteScaleStore::new(pool.clone())),
            price_strategy: Arc::new(jxc_infrastructure::SqlitePriceStrategyWriter::new(
                pool.clone(),
            )),
        },
        Arc::new(SqliteDatabase(pool.clone())),
        build_rate_limiter(config).await,
        sku_gen,
    )
    .await;
    spawn_outbox(
        SqliteOutboxRepository::new(pool.clone()),
        Arc::new(SqliteExpiryNotificationRepository::new(pool)),
    );
    Ok(Some(state))
}

async fn run_migrations(
    migrator: Arc<dyn jxc_application::Migrator>,
    config: &Config,
) -> Result<()> {
    if config.run_migrations {
        migrator.migrate().await?;
        info!("database migrations completed");
    }
    Ok(())
}

async fn bootstrap_admin<A: AdminBootstrap + ?Sized>(
    config: &Config,
    bootstrap: &A,
    password_hasher: &dyn PasswordHasher,
) -> Result<()> {
    let tenant_id = TenantId::new();
    let now = chrono::Utc::now();
    let user = User {
        id: UserId::new(),
        tenant_id,
        username: config.bootstrap_admin_username.clone(),
        password_hash: password_hasher.hash(&config.bootstrap_admin_password)?,
        display_name: "系统管理员".into(),
        role: Role::Admin,
        active: true,
        created_at: now,
        updated_at: now,
    };
    bootstrap
        .bootstrap_if_empty(tenant_id, &config.bootstrap_tenant_name, &user)
        .await?;
    info!(username = %config.bootstrap_admin_username, "bootstrap admin ensured");
    Ok(())
}

struct RepositoryHandles {
    products: Arc<dyn ProductRepository>,
    warehouses: Arc<dyn WarehouseRepository>,
    partners: Arc<dyn PartnerRepository>,
    purchase_orders: Arc<dyn PurchaseOrderRepository>,
    sales_orders: Arc<dyn SalesOrderRepository>,
    stock: Arc<dyn StockRepository>,
    users: Arc<dyn UserRepository>,
    sessions: Arc<dyn SessionRepository>,
    audit_logs: Arc<dyn AuditLogRepository>,
    catalog: Arc<dyn jxc_domain::CatalogRepository>,
    foundation: Arc<dyn jxc_domain::FoundationRepository>,
    openings: Arc<dyn OpeningRepository>,
    scale: Arc<dyn jxc_domain::ScaleRepository>,
    price_strategy: Arc<dyn jxc_domain::PriceStrategyRepository>,
    warehouse_scopes: Arc<dyn WarehouseScopeRepository>,
    stock_bill_repository: Arc<dyn jxc_application::StockBillRepository>,
    accounting_period_repository: Arc<dyn jxc_application::AccountingPeriodRepository>,
    goods: Arc<dyn GoodsRepository>,
    units: Arc<dyn UnitRepository>,
    external_mappings: Arc<dyn ExternalMappingRepository>,
    stock_query: Arc<dyn jxc_application::StockLedgerQueryRepository>,
    reconciliation_inspection: Arc<dyn jxc_application::ReconciliationInspectionRepository>,
    expiry_notifications: Arc<dyn ExpiryNotificationRepository>,
    stock_reservations: Arc<dyn jxc_application::StockReservationRepository>,
    costing_method_changes: Arc<dyn jxc_domain::CostingMethodChangeRepository>,
    month_end_closings: Arc<dyn MonthEndClosingRepository>,
    ledger: Arc<dyn jxc_application::StockLedger>,
    imports: Arc<dyn ImportRepository>,
    boms: Arc<dyn BomRepository>,
    attributes: Arc<dyn AttributeRepository>,
    serial_numbers: Arc<dyn SerialNumberRepository>,
    price_lists: Arc<dyn PriceListRepository>,
}

#[cfg(feature = "postgres")]
impl RepositoryHandles {
    fn from_pg(repositories: &jxc_infrastructure::PgRepositories) -> Self {
        Self {
            products: repositories.product_repository(),
            warehouses: repositories.warehouse_repository(),
            partners: repositories.partner_repository(),
            purchase_orders: repositories.purchase_order_repository(),
            sales_orders: repositories.sales_order_repository(),
            stock: repositories.stock_repository(),
            users: repositories.user_repository(),
            sessions: repositories.session_repository(),
            audit_logs: repositories.audit_log_repository(),
            catalog: repositories.catalog_repository(),
            foundation: repositories.foundation_repository(),
            openings: repositories.opening_repository(),
            scale: Arc::new(jxc_infrastructure::PgScaleStore::new(
                repositories.pool.clone(),
            )),
            price_strategy: Arc::new(jxc_infrastructure::PgPriceStrategyRepository::new(
                repositories.pool.clone(),
            )),
            warehouse_scopes: Arc::new(jxc_infrastructure::PgWarehouseScopeRepository::new(
                repositories.pool.clone(),
            )),
            stock_bill_repository: Arc::new(jxc_infrastructure::PgStockBillRepository::new(
                repositories.pool.clone(),
            )),
            accounting_period_repository: Arc::new(
                jxc_infrastructure::PgAccountingPeriodRepository::new(repositories.pool.clone()),
            ),
            goods: Arc::new(jxc_infrastructure::PgGoodsRepository::new(
                repositories.pool.clone(),
            )),
            units: Arc::new(jxc_infrastructure::PgUnitRepository::new(
                repositories.pool.clone(),
            )),
            external_mappings: Arc::new(jxc_infrastructure::PgExternalMappingRepository::new(
                repositories.pool.clone(),
            )),
            stock_query: Arc::new(jxc_infrastructure::PgStockQueryRepository::new(
                repositories.pool.clone(),
            )),
            reconciliation_inspection: Arc::new(
                jxc_infrastructure::PgReconciliationInspectionRepository::new(
                    repositories.pool.clone(),
                ),
            ),
            expiry_notifications: Arc::new(
                jxc_infrastructure::PgExpiryNotificationRepository::new(repositories.pool.clone()),
            ),
            stock_reservations: Arc::new(jxc_infrastructure::PgStockReservationRepository::new(
                repositories.pool.clone(),
            )),
            costing_method_changes: Arc::new(
                jxc_infrastructure::PgCostingMethodChangeRepository::new(repositories.pool.clone()),
            ),
            month_end_closings: Arc::new(jxc_infrastructure::PgMonthEndClosingRepository::new(
                repositories.pool.clone(),
            )),
            ledger: Arc::new(jxc_infrastructure::PgStockLedger::new(
                repositories.pool.clone(),
            )),
            imports: Arc::new(jxc_infrastructure::PgImportRepository::new(
                repositories.pool.clone(),
            )),
            boms: Arc::new(jxc_infrastructure::PgBomRepository::new(
                repositories.pool.clone(),
            )),
            attributes: Arc::new(jxc_infrastructure::PgAttributeRepository::new(
                repositories.pool.clone(),
            )),
            serial_numbers: Arc::new(jxc_infrastructure::PgSerialNumberRepository::new(
                repositories.pool.clone(),
            )),
            price_lists: Arc::new(jxc_infrastructure::PgPriceListRepository::new(
                repositories.pool.clone(),
            )),
        }
    }
}

#[cfg(feature = "sqlite")]
impl RepositoryHandles {
    fn from_sqlite(repositories: &jxc_infrastructure::SqliteRepositories) -> Self {
        Self {
            products: repositories.product_repository(),
            warehouses: repositories.warehouse_repository(),
            partners: repositories.partner_repository(),
            purchase_orders: repositories.purchase_order_repository(),
            sales_orders: repositories.sales_order_repository(),
            stock: repositories.stock_repository(),
            users: repositories.user_repository(),
            sessions: repositories.session_repository(),
            audit_logs: repositories.audit_log_repository(),
            catalog: repositories.catalog_repository(),
            foundation: repositories.foundation_repository(),
            openings: repositories.opening_repository(),
            scale: Arc::new(jxc_infrastructure::SqliteScaleStore::new(
                repositories.pool().clone(),
            )),
            price_strategy: Arc::new(jxc_infrastructure::SqlitePriceStrategyRepository::new(
                repositories.pool().clone(),
            )),
            warehouse_scopes: Arc::new(jxc_infrastructure::SqliteWarehouseScopeRepository::new(
                repositories.pool().clone(),
            )),
            stock_bill_repository: Arc::new(jxc_infrastructure::SqliteStockBillRepository::new(
                repositories.pool().clone(),
            )),
            accounting_period_repository: Arc::new(
                jxc_infrastructure::SqliteAccountingPeriodRepository::new(
                    repositories.pool().clone(),
                ),
            ),
            goods: Arc::new(jxc_infrastructure::SqliteGoodsRepository::new(
                repositories.pool().clone(),
            )),
            units: Arc::new(jxc_infrastructure::SqliteUnitRepository::new(
                repositories.pool().clone(),
            )),
            external_mappings: Arc::new(jxc_infrastructure::SqliteExternalMappingRepository::new(
                repositories.pool().clone(),
            )),
            stock_query: Arc::new(jxc_infrastructure::SqliteStockQueryRepository::new(
                repositories.pool().clone(),
            )),
            reconciliation_inspection: Arc::new(
                jxc_infrastructure::SqliteReconciliationInspectionRepository::new(
                    repositories.pool().clone(),
                ),
            ),
            expiry_notifications: Arc::new(
                jxc_infrastructure::SqliteExpiryNotificationRepository::new(
                    repositories.pool().clone(),
                ),
            ),
            stock_reservations: Arc::new(
                jxc_infrastructure::SqliteStockReservationRepository::new(
                    repositories.pool().clone(),
                ),
            ),
            costing_method_changes: Arc::new(
                jxc_infrastructure::SqliteCostingMethodChangeRepository::new(
                    repositories.pool().clone(),
                ),
            ),
            month_end_closings: Arc::new(jxc_infrastructure::SqliteMonthEndClosingRepository::new(
                repositories.pool().clone(),
            )),
            ledger: Arc::new(jxc_infrastructure::SqliteStockLedger::new(
                repositories.pool().clone(),
            )),
            imports: Arc::new(jxc_infrastructure::SqliteImportRepository::new(
                repositories.pool().clone(),
            )),
            boms: Arc::new(jxc_infrastructure::SqliteBomRepository::new(
                repositories.pool().clone(),
            )),
            attributes: Arc::new(jxc_infrastructure::SqliteAttributeRepository::new(
                repositories.pool().clone(),
            )),
            serial_numbers: Arc::new(jxc_infrastructure::SqliteSerialNumberRepository::new(
                repositories.pool().clone(),
            )),
            price_lists: Arc::new(jxc_infrastructure::SqlitePriceListRepository::new(
                repositories.pool().clone(),
            )),
        }
    }
}

struct WriterHandles {
    master_data: Arc<dyn jxc_application::MasterDataWritePort>,
    catalog: Arc<dyn jxc_application::CatalogWritePort>,
    purchase: Arc<dyn jxc_application::PurchaseOrderWritePort>,
    sales: Arc<dyn jxc_application::SalesOrderWritePort>,
    inventory: Arc<dyn jxc_application::InventoryWritePort>,
    foundation: Arc<dyn jxc_application::FoundationWritePort>,
    opening: Arc<dyn jxc_application::OpeningWritePort>,
    scale: Arc<dyn jxc_application::ScaleWritePort>,
    price_strategy: Arc<dyn jxc_application::PriceStrategyWritePort>,
}

#[allow(clippy::too_many_arguments)]
async fn assemble_state(
    config: &Config,
    repositories: RepositoryHandles,
    writers: WriterHandles,
    database: Arc<dyn DatabaseHealth>,
    rate_limiter: RateLimiter,
    sku_gen: Arc<dyn jxc_domain::SkuGenerator>,
) -> AppState {
    let numbers: Arc<dyn DocumentNumberGenerator> = Arc::new(DefaultDocumentNumberGenerator);
    let pricing: Arc<dyn PriceStrategy> = Arc::new(DefaultPriceStrategy);
    let stock_bills = Arc::new(StockBillService::new(
        repositories.stock_bill_repository,
        repositories.warehouse_scopes.clone(),
        numbers.clone(),
        repositories.audit_logs.clone(),
    ));
    let costing_method_changes = Arc::new(CostingMethodChangeService::new(
        repositories.costing_method_changes,
        repositories.accounting_period_repository.clone(),
        repositories.audit_logs.clone(),
        repositories.goods.clone(),
    ));
    let month_end_closings = Arc::new(MonthEndClosingService::new(
        repositories.month_end_closings,
        repositories.ledger,
        repositories.accounting_period_repository.clone(),
        repositories.audit_logs.clone(),
        repositories.goods.clone(),
        repositories.warehouses.clone(),
    ));
    let import_batches = Arc::new(ImportBatchService::new(
        repositories.imports,
        repositories.external_mappings.clone(),
        repositories.accounting_period_repository.clone(),
        repositories.audit_logs.clone(),
    ));
    let boms = Arc::new(BomService::new(
        repositories.boms.clone(),
        repositories.goods.clone(),
    ));
    let attributes = Arc::new(AttributeService::new(
        repositories.attributes.clone(),
        repositories.goods.clone(),
    ));
    let serial_numbers = Arc::new(SerialNumberService::new(
        repositories.serial_numbers.clone(),
        repositories.goods.clone(),
    ));
    let price_lists = Arc::new(PriceListService::new(
        repositories.price_lists.clone(),
        repositories.goods.clone(),
        repositories.partners.clone(),
    ));
    let accounting_periods = Arc::new(AccountingPeriodService::new(
        repositories.accounting_period_repository,
    ));
    let goods = Arc::new(GoodsService::new(
        repositories.goods.clone(),
        repositories.units,
        repositories.scale.clone(),
        repositories.products.clone(),
    ));
    let external_mappings = Arc::new(ExternalMappingService::new(repositories.external_mappings));
    let reconciliation_inspection = Arc::new(ReconciliationInspectionService::new(
        repositories.reconciliation_inspection,
        repositories.stock_query.clone(),
    ));
    let stock_query = Arc::new(StockQueryService::new(
        repositories.stock_query,
        repositories.warehouse_scopes.clone(),
    ));
    let expiry_notifications = Arc::new(ExpiryNotificationService::new(
        repositories.expiry_notifications.clone(),
        repositories.warehouse_scopes.clone(),
    ));
    spawn_expiry_scanner(repositories.expiry_notifications);
    let stock_reservations = Arc::new(StockReservationService::new(
        repositories.stock_reservations,
        repositories.warehouse_scopes.clone(),
    ));
    let auth = Arc::new(AuthService::new(
        repositories.users,
        repositories.sessions.clone(),
        Arc::new(Argon2PasswordHasher),
        config.session_ttl_hours,
    ));
    let state = AppState {
        master_data: Arc::new(
            MasterDataService::new_with_sku_gen(
                repositories.products.clone(),
                repositories.warehouses.clone(),
                repositories.partners.clone(),
                repositories.catalog.clone(),
                writers.master_data,
                Some(repositories.foundation.clone()),
                sku_gen,
            )
            .with_goods_repository(repositories.goods.clone()),
        ),
        foundation: Arc::new(FoundationService::new(
            repositories.foundation,
            writers.foundation,
        )),
        opening: Arc::new(OpeningService::new(repositories.openings, writers.opening)),
        catalog: Arc::new(
            CatalogService::new(
                repositories.catalog.clone(),
                writers.catalog,
                repositories.products.clone(),
                repositories.partners.clone(),
                repositories.warehouses.clone(),
            )
            .with_goods_repository(repositories.goods.clone()),
        ),
        purchase: Arc::new(
            PurchaseService::new(
                repositories.purchase_orders,
                repositories.partners.clone(),
                repositories.warehouses.clone(),
                repositories.products.clone(),
                writers.purchase,
                numbers.clone(),
                pricing.clone(),
                repositories.catalog.clone(),
            )
            .with_price_lists(price_lists.clone()),
        ),
        sales: Arc::new(
            SalesService::new(
                repositories.sales_orders,
                repositories.partners.clone(),
                repositories.warehouses.clone(),
                repositories.products.clone(),
                writers.sales,
                numbers,
                pricing,
                repositories.catalog.clone(),
            )
            .with_price_lists(price_lists.clone()),
        ),
        stock_bills,
        accounting_periods,
        goods,
        external_mappings,
        stock_query,
        reconciliation_inspection,
        expiry_notifications,
        stock_reservations,
        inventory: Arc::new(InventoryService::new(
            repositories.stock,
            writers.inventory,
            repositories.warehouse_scopes,
        )),
        scale: Arc::new(ScaleService::new(
            repositories.scale,
            writers.scale,
            repositories.products.clone(),
            repositories.goods.clone(),
            repositories.warehouses.clone(),
            repositories.catalog.clone(),
        )),
        master_data_audit: Arc::new(MasterDataAuditService::new(repositories.goods.clone())),
        price_strategy: Arc::new(
            PriceStrategyService::new(
                repositories.price_strategy,
                writers.price_strategy,
                repositories.products.clone(),
                repositories.partners.clone(),
            )
            .with_catalog_repository(repositories.catalog.clone()),
        ),
        auth: auth.clone(),
        costing_method_changes,
        month_end_closings,
        import_batches,
        boms,
        attributes,
        serial_numbers,
        price_lists,
        sessions: repositories.sessions,
        audit_logs: repositories.audit_logs,
        database,
        rate_limiter: Arc::new(rate_limiter),
        cookie_secure: config.cookie_secure,
        session_ttl_seconds: config.session_ttl_hours * 3600,
    };
    spawn_session_cleanup(auth);
    state
}

async fn build_rate_limiter(config: &Config) -> RateLimiter {
    let local: Arc<dyn RateLimitStore> = Arc::new(LocalRateLimitStore::default());
    if config.rate_limit_mode == RateLimitMode::Local {
        return RateLimiter::new().with_store(local);
    }

    #[cfg(feature = "redis")]
    {
        let url = config.redis_url.as_deref().expect("validated redis_url");
        match jxc_infrastructure::RedisRateLimitStore::connect(url, config.redis_max_connections)
            .await
        {
            Some(store) => RateLimiter::new().with_store(Arc::new(store)),
            None => RateLimiter::new().with_store(local),
        }
    }
    #[cfg(not(feature = "redis"))]
    {
        RateLimiter::new().with_store(local)
    }
}

fn spawn_outbox<R>(repository: R, expiry_repository: Arc<dyn ExpiryNotificationRepository>)
where
    R: OutboxRepository + Send + 'static,
{
    tokio::spawn(async move {
        let dispatcher = OutboxDispatcher::new(
            repository,
            vec![
                Arc::new(SalesShippedTracingHandler)
                    as Arc<dyn jxc_application::DomainEventHandler>,
                Arc::new(crate::expiry_webhook::ExpiryWebhookHandler::new(
                    expiry_repository,
                )),
            ],
        );
        loop {
            if let Err(error) = dispatcher.dispatch_once().await {
                tracing::error!(%error, "outbox dispatch failed");
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
}

fn spawn_expiry_scanner(repository: Arc<dyn ExpiryNotificationRepository>) {
    tokio::spawn(async move {
        loop {
            if let Err(error) = repository.scan_expiry_alerts(chrono::Utc::now()).await {
                tracing::warn!(%error, "expiry alert scan failed");
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}

fn spawn_session_cleanup(auth: Arc<AuthService>) {
    tokio::spawn(async move {
        loop {
            if let Err(error) = auth.cleanup_sessions().await {
                tracing::warn!(%error, "session cleanup failed");
            }
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}
