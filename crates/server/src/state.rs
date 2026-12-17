use std::sync::Arc;

use jxc_application::{
    AccountingPeriodService, AuthService, CatalogService, CostingMethodChangeService,
    DatabaseHealth, ExpiryNotificationService, ExternalMappingService, FoundationService,
    GoodsService, InventoryService, MasterDataAuditService, MasterDataService, OpeningService,
    PriceStrategyService, PurchaseService, SalesService, ScaleService, StockBillService,
    StockQueryService, StockReservationService,
};
use jxc_domain::{AuditLogRepository, SessionRepository};

use crate::rate_limit::RateLimiter;

#[derive(Clone)]
pub struct AppState {
    pub auth: Arc<AuthService>,
    pub master_data: Arc<MasterDataService>,
    pub master_data_audit: Arc<MasterDataAuditService>,
    pub catalog: Arc<CatalogService>,
    pub foundation: Arc<FoundationService>,
    pub opening: Arc<OpeningService>,
    pub purchase: Arc<PurchaseService>,
    pub sales: Arc<SalesService>,
    pub inventory: Arc<InventoryService>,
    pub scale: Arc<ScaleService>,
    pub price_strategy: Arc<PriceStrategyService>,
    pub stock_bills: Arc<StockBillService>,
    pub accounting_periods: Arc<AccountingPeriodService>,
    pub goods: Arc<GoodsService>,
    pub external_mappings: Arc<ExternalMappingService>,
    pub stock_query: Arc<StockQueryService>,
    pub expiry_notifications: Arc<ExpiryNotificationService>,
    pub stock_reservations: Arc<StockReservationService>,
    pub costing_method_changes: Arc<CostingMethodChangeService>,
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
