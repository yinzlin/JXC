mod auth;
mod config;
mod error;
mod handlers;
mod rate_limit;
mod routes;
mod state;

use std::{net::SocketAddr, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use axum::serve;
use jxc_application::{
    AuthService, DefaultDocumentNumberGenerator, DefaultPriceStrategy, DocumentNumberGenerator,
    InventoryService, MasterDataService, OutboxDispatcher, PriceStrategy, PurchaseService,
    SalesService,
};
use jxc_domain::TenantId;
use jxc_infrastructure::{
    Argon2PasswordHasher, PgInventoryWriter, PgMasterDataWriter, PgOutboxRepository,
    PgPurchaseOrderWriter, PgRepositories, PgSalesOrderWriter, RedisRateLimitStore,
};
use jxc_sample_industry::SalesShippedTracingHandler;
use tokio::{net::TcpListener, signal};
use tracing::{info, warn};
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

use crate::{config::Config, routes::router, state::AppState};

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    init_tracing();
    let config = Config::from_env()?;
    if config.bootstrap_admin_password == "admin12345" {
        warn!("正在使用默认开发管理员密码，生产环境必须通过 BOOTSTRAP_ADMIN_PASSWORD 覆盖");
    }

    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(config.database_max_connections)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&config.database_url)
        .await
        .context("无法连接 PostgreSQL")?;
    if config.run_migrations {
        sqlx::migrate!("../../migrations")
            .run(&pool)
            .await
            .context("数据库迁移失败")?;
    }
    if std::env::var("MIGRATE_ONLY")
        .ok()
        .and_then(|value| value.parse::<bool>().ok())
        .unwrap_or(false)
    {
        info!("database migrations completed");
        return Ok(());
    }

    let repositories = Arc::new(PgRepositories::new(pool.clone()));
    let password_hasher: Arc<dyn jxc_application::PasswordHasher> = Arc::new(Argon2PasswordHasher);
    bootstrap_admin(&config, &pool, password_hasher.clone()).await?;

    let products = repositories.product_repository();
    let warehouses = repositories.warehouse_repository();
    let partners = repositories.partner_repository();
    let purchase_orders = repositories.purchase_order_repository();
    let sales_orders = repositories.sales_order_repository();
    let stock = repositories.stock_repository();
    let users = repositories.user_repository();
    let sessions = repositories.session_repository();
    let audit_logs = repositories.audit_log_repository();
    let numbers: Arc<dyn DocumentNumberGenerator> = Arc::new(DefaultDocumentNumberGenerator);
    let pricing: Arc<dyn PriceStrategy> = Arc::new(DefaultPriceStrategy);

    let purchase_writer: Arc<dyn jxc_application::PurchaseOrderWritePort> =
        Arc::new(PgPurchaseOrderWriter::new(pool.clone()));
    let sales_writer: Arc<dyn jxc_application::SalesOrderWritePort> =
        Arc::new(PgSalesOrderWriter::new(pool.clone()));
    let inventory_writer: Arc<dyn jxc_application::InventoryWritePort> =
        Arc::new(PgInventoryWriter::new(pool.clone()));
    let master_data_writer: Arc<dyn jxc_application::MasterDataWritePort> =
        Arc::new(PgMasterDataWriter::new(pool.clone()));

    let auth = Arc::new(AuthService::new(
        users,
        sessions.clone(),
        password_hasher,
        config.session_ttl_hours,
    ));
    let redis_rate_limiter = match config.redis_url.as_deref() {
        Some(url) => RedisRateLimitStore::connect(url, config.redis_max_connections).await,
        None => None,
    };
    let state = AppState {
        master_data: Arc::new(MasterDataService::new(
            products.clone(),
            warehouses.clone(),
            partners.clone(),
            master_data_writer,
        )),
        purchase: Arc::new(PurchaseService::new(
            purchase_orders,
            partners.clone(),
            warehouses.clone(),
            products.clone(),
            purchase_writer,
            numbers.clone(),
            pricing.clone(),
        )),
        sales: Arc::new(SalesService::new(
            sales_orders,
            partners,
            warehouses,
            products,
            sales_writer,
            numbers,
            pricing,
        )),
        inventory: Arc::new(InventoryService::new(stock, inventory_writer)),
        auth: auth.clone(),
        sessions,
        audit_logs,
        pool: pool.clone(),
        rate_limiter: Arc::new(
            crate::rate_limit::RateLimiter::new().with_redis(redis_rate_limiter),
        ),
        cookie_secure: config.cookie_secure,
        session_ttl_seconds: config.session_ttl_hours * 3600,
    };

    spawn_outbox_dispatcher(pool.clone());
    spawn_session_cleanup(auth);

    let address = format!("{}:{}", config.host, config.port);
    let listener = TcpListener::bind(&address)
        .await
        .context("无法绑定 HTTP 监听地址")?;
    info!(address = %address, "JXC server started");
    serve(
        listener,
        router(state, &config.frontend_origin)?.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .context("HTTP 服务异常退出")?;
    Ok(())
}

fn init_tracing() {
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with(tracing_subscriber::fmt::layer().with_target(false))
        .init();
}

async fn bootstrap_admin(
    config: &Config,
    pool: &sqlx::PgPool,
    password_hasher: Arc<dyn jxc_application::PasswordHasher>,
) -> Result<()> {
    let mut transaction = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(1936029294, 1)")
        .execute(&mut *transaction)
        .await?;
    let user_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&mut *transaction)
        .await?;
    if user_count > 0 {
        return Ok(());
    }

    let tenant_id = TenantId::new();
    sqlx::query("INSERT INTO tenants (id, name) VALUES ($1,$2)")
        .bind(tenant_id.as_uuid())
        .bind(&config.bootstrap_tenant_name)
        .execute(&mut *transaction)
        .await?;
    let now = chrono::Utc::now();
    let password_hash = password_hasher.hash(&config.bootstrap_admin_password)?;
    sqlx::query(
        r#"INSERT INTO users
            (id, tenant_id, username, password_hash, display_name, role, active, created_at, updated_at)
           VALUES ($1,$2,$3,$4,$5,'admin',true,$6,$7)"#,
    )
    .bind(jxc_domain::UserId::new().as_uuid())
    .bind(tenant_id.as_uuid())
    .bind(&config.bootstrap_admin_username)
    .bind(password_hash)
    .bind("系统管理员")
    .bind(now)
    .bind(now)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    info!(username = %config.bootstrap_admin_username, tenant_id = %tenant_id, "bootstrap admin created");
    Ok(())
}

fn spawn_outbox_dispatcher(pool: sqlx::PgPool) {
    tokio::spawn(async move {
        let dispatcher = OutboxDispatcher::new(
            PgOutboxRepository::new(pool),
            vec![SalesShippedTracingHandler],
        );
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

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut terminate = signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("无法安装 SIGTERM 处理器");
        tokio::select! {
            result = signal::ctrl_c() => {
                if let Err(error) = result {
                    tracing::error!(%error, "failed to install shutdown signal");
                }
            }
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        if let Err(error) = signal::ctrl_c().await {
            tracing::error!(%error, "failed to install shutdown signal");
        }
    }
    info!("shutdown signal received");
}
