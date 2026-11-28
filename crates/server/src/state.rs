use std::sync::Arc;

use jxc_application::{
    AuthService, DatabaseHealth, InventoryService, MasterDataService, PurchaseService, SalesService,
};
use jxc_domain::{AuditLogRepository, SessionRepository};

use crate::rate_limit::RateLimiter;

#[derive(Clone)]
pub struct AppState {
    pub auth: Arc<AuthService>,
    pub master_data: Arc<MasterDataService>,
    pub purchase: Arc<PurchaseService>,
    pub sales: Arc<SalesService>,
    pub inventory: Arc<InventoryService>,
    pub sessions: Arc<dyn SessionRepository>,
    pub audit_logs: Arc<dyn AuditLogRepository>,
    pub database: Arc<dyn DatabaseHealth>,
    pub rate_limiter: Arc<RateLimiter>,
    pub cookie_secure: bool,
    pub session_ttl_seconds: i64,
}

impl AppState {
    pub fn auth_session_ttl_seconds(&self) -> i64 {
        self.session_ttl_seconds
    }
}
