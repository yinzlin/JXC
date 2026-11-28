use std::{sync::Arc, time::Duration};

use anyhow::Result;
use jxc_application::{
    AdminBootstrap, AppError, AuthService, DatabaseHealth, DefaultDocumentNumberGenerator,
    DefaultPriceStrategy, DocumentNumberGenerator, InventoryService, MasterDataService,
    OutboxDispatcher, OutboxRepository, PasswordHasher, PriceStrategy, PurchaseService,
    RateLimitStore, SalesService,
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
        PgAdminBootstrap, PgDatabase, PgInventoryWriter, PgMasterDataWriter, PgMigrator,
        PgOutboxRepository, PgPurchaseOrderWriter, PgRepositories, PgSalesOrderWriter,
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

    let state = assemble_state(
        config,
        RepositoryHandles::from_pg(&repositories),
        WriterHandles {
            master_data: Arc::new(PgMasterDataWriter::new(pool.clone())),
            purchase: Arc::new(PgPurchaseOrderWriter::new(pool.clone())),
            sales: Arc::new(PgSalesOrderWriter::new(pool.clone())),
            inventory: Arc::new(PgInventoryWriter::new(pool.clone())),
        },
        Arc::new(PgDatabase(pool.clone())),
        build_rate_limiter(config).await,
    )
    .await;
    spawn_outbox(PgOutboxRepository::new(pool));
    Ok(Some(state))
}

#[cfg(feature = "sqlite")]
async fn build_sqlite(config: &Config) -> Result<Option<AppState>> {
    use jxc_infrastructure::{
        SqliteAdminBootstrap, SqliteDatabase, SqliteInventoryWriter, SqliteMasterDataWriter,
        SqliteMigrator, SqliteOutboxRepository, SqlitePurchaseOrderWriter, SqliteRepositories,
        SqliteSalesOrderWriter,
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

    let state = assemble_state(
        config,
        RepositoryHandles::from_sqlite(&repositories),
        WriterHandles {
            master_data: Arc::new(SqliteMasterDataWriter::new(pool.clone())),
            purchase: Arc::new(SqlitePurchaseOrderWriter::new(pool.clone())),
            sales: Arc::new(SqliteSalesOrderWriter::new(pool.clone())),
            inventory: Arc::new(SqliteInventoryWriter::new(pool.clone())),
        },
        Arc::new(SqliteDatabase(pool.clone())),
        build_rate_limiter(config).await,
    )
    .await;
    spawn_outbox(SqliteOutboxRepository::new(pool));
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
        }
    }
}

struct WriterHandles {
    master_data: Arc<dyn jxc_application::MasterDataWritePort>,
    purchase: Arc<dyn jxc_application::PurchaseOrderWritePort>,
    sales: Arc<dyn jxc_application::SalesOrderWritePort>,
    inventory: Arc<dyn jxc_application::InventoryWritePort>,
}

#[allow(clippy::too_many_arguments)]
async fn assemble_state(
    config: &Config,
    repositories: RepositoryHandles,
    writers: WriterHandles,
    database: Arc<dyn DatabaseHealth>,
    rate_limiter: RateLimiter,
) -> AppState {
    let numbers: Arc<dyn DocumentNumberGenerator> = Arc::new(DefaultDocumentNumberGenerator);
    let pricing: Arc<dyn PriceStrategy> = Arc::new(DefaultPriceStrategy);
    let auth = Arc::new(AuthService::new(
        repositories.users,
        repositories.sessions.clone(),
        Arc::new(Argon2PasswordHasher),
        config.session_ttl_hours,
    ));
    let state = AppState {
        master_data: Arc::new(MasterDataService::new(
            repositories.products.clone(),
            repositories.warehouses.clone(),
            repositories.partners.clone(),
            writers.master_data,
        )),
        purchase: Arc::new(PurchaseService::new(
            repositories.purchase_orders,
            repositories.partners.clone(),
            repositories.warehouses.clone(),
            repositories.products.clone(),
            writers.purchase,
            numbers.clone(),
            pricing.clone(),
        )),
        sales: Arc::new(SalesService::new(
            repositories.sales_orders,
            repositories.partners,
            repositories.warehouses,
            repositories.products,
            writers.sales,
            numbers,
            pricing,
        )),
        inventory: Arc::new(InventoryService::new(repositories.stock, writers.inventory)),
        auth: auth.clone(),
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

fn spawn_outbox<R>(repository: R)
where
    R: OutboxRepository + Send + 'static,
{
    tokio::spawn(async move {
        let dispatcher = OutboxDispatcher::new(repository, vec![SalesShippedTracingHandler]);
        loop {
            if let Err(error) = dispatcher.dispatch_once().await {
                tracing::error!(%error, "outbox dispatch failed");
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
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
