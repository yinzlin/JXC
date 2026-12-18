mod auth;
#[cfg(feature = "sqlite")]
mod backup;
mod composition;
mod config;
mod error;
mod expiry_webhook;
mod handlers;
#[cfg(feature = "sqlite")]
mod importer;
mod rate_limit;
mod routes;
#[cfg(all(feature = "sqlite", feature = "postgres"))]
mod sqlite_to_pg;
mod state;
#[cfg(feature = "embedded-web")]
mod web;

use std::net::SocketAddr;

use anyhow::{Context, Result};
use axum::serve;
use tokio::{net::TcpListener, signal};
use tracing::{info, warn};
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

use crate::{config::Config, routes::router};

#[tokio::main]
async fn main() -> Result<()> {
    #[cfg(feature = "sqlite")]
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(feature = "sqlite")]
    if let Some(sub) = arguments.first().map(String::as_str) {
        match sub {
            "backup" => return backup::run(&arguments[1..]).await,
            "import" => return importer::run(&arguments[1..]).await,
            #[cfg(feature = "postgres")]
            "migrate-to-pg" => return sqlite_to_pg::run(&arguments[1..]).await,
            _ => {}
        }
    }
    dotenvy::dotenv().ok();
    init_tracing();
    let config = Config::from_env()?;
    if config.bootstrap_admin_password == "admin12345" {
        warn!(
            "BOOTSTRAP_ADMIN_PASSWORD 未配置；仅空库初始化会使用开发默认密码，已有数据库密码不受影响"
        );
    }

    let Some(state) = composition::build(&config).await? else {
        return Ok(());
    };
    let application = router(state, &config.frontend_origin)?;
    #[cfg(feature = "embedded-web")]
    let application = if config.web_mode == crate::config::WebMode::Embedded {
        web::embed(application)
    } else {
        application
    };

    let address = format!("{}:{}", config.host, config.port);
    let listener = TcpListener::bind(&address)
        .await
        .context("无法绑定 HTTP 监听地址")?;
    info!(%address, profile = ?config.profile, web_mode = ?config.web_mode, "JXC server started");
    serve(
        listener,
        application.into_make_service_with_connect_info::<SocketAddr>(),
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
