use std::sync::Arc;

use jxc_application::{
    AccountingPeriodService, AttributeService, AuthService, BomService, CatalogService,
    CostingMethodChangeService, DatabaseHealth, ExpiryNotificationService, ExternalMappingService,
    FoundationService, GoodsService, ImportBatchService, InventoryService, MasterDataAuditService,
    MasterDataService, MonthEndClosingService, OpeningService, PriceListService,
    PriceStrategyService, PurchaseService, ReconciliationInspectionService, SalesService,
    ScaleService, SerialNumberService, StockBillService, StockQueryService,
    StockReservationService,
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
    pub attributes: Arc<AttributeService>,
    pub serial_numbers: Arc<SerialNumberService>,
    pub price_strategy: Arc<PriceStrategyService>,
    pub boms: Arc<BomService>,
    pub price_lists: Arc<PriceListService>,
    pub stock_bills: Arc<StockBillService>,
    pub accounting_periods: Arc<AccountingPeriodService>,
    pub goods: Arc<GoodsService>,
    pub external_mappings: Arc<ExternalMappingService>,
    pub stock_query: Arc<StockQueryService>,
    pub reconciliation_inspection: Arc<ReconciliationInspectionService>,
    pub expiry_notifications: Arc<ExpiryNotificationService>,
    pub stock_reservations: Arc<StockReservationService>,
    pub costing_method_changes: Arc<CostingMethodChangeService>,
    pub month_end_closings: Arc<MonthEndClosingService>,
    pub import_batches: Arc<ImportBatchService>,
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
