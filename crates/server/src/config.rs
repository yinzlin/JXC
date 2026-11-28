use std::env;

use anyhow::{Context, Result};

#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub database_max_connections: u32,
    pub redis_url: Option<String>,
    pub redis_max_connections: usize,
    pub run_migrations: bool,
    pub host: String,
    pub port: u16,
    pub frontend_origin: String,
    pub cookie_secure: bool,
    pub session_ttl_hours: i64,
    pub bootstrap_tenant_name: String,
    pub bootstrap_admin_username: String,
    pub bootstrap_admin_password: String,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        Ok(Self {
            database_url: env::var("DATABASE_URL").context("缺少 DATABASE_URL 环境变量")?,
            database_max_connections: env::var("DATABASE_MAX_CONNECTIONS")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(20),
            redis_url: env::var("REDIS_URL")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            redis_max_connections: env::var("REDIS_MAX_CONNECTIONS")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(16),
            run_migrations: env::var("RUN_MIGRATIONS")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(true),
            host: env::var("HOST").unwrap_or_else(|_| "0.0.0.0".into()),
            port: env::var("PORT")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(3000),
            frontend_origin: env::var("FRONTEND_ORIGIN")
                .unwrap_or_else(|_| "http://127.0.0.1:8080".into()),
            cookie_secure: env::var("COOKIE_SECURE")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(false),
            session_ttl_hours: env::var("SESSION_TTL_HOURS")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(12),
            bootstrap_tenant_name: env::var("BOOTSTRAP_TENANT_NAME")
                .unwrap_or_else(|_| "默认租户".into()),
            bootstrap_admin_username: env::var("BOOTSTRAP_ADMIN_USERNAME")
                .unwrap_or_else(|_| "admin".into()),
            bootstrap_admin_password: env::var("BOOTSTRAP_ADMIN_PASSWORD")
                .unwrap_or_else(|_| "admin12345".into()),
        })
    }
}
