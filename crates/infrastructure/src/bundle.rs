use std::sync::Arc;

use jxc_application::RepositoryBundle;
use jxc_domain::*;

use crate::repositories::{
    auth::{PgAuditLogRepository, PgSessionRepository, PgUserRepository},
    catalog::PgCatalogRepository,
    foundation::PgFoundationRepository,
    master_data::{PgPartnerRepository, PgProductRepository, PgWarehouseRepository},
    opening::PgOpeningRepository,
    orders::{PgPurchaseOrderRepository, PgSalesOrderRepository},
    stock::PgStockRepository,
};

pub struct PgRepositories {
    pub pool: sqlx::PgPool,
    products: Arc<PgProductRepository>,
    warehouses: Arc<PgWarehouseRepository>,
    partners: Arc<PgPartnerRepository>,
    purchase_orders: Arc<PgPurchaseOrderRepository>,
    sales_orders: Arc<PgSalesOrderRepository>,
    stock: Arc<PgStockRepository>,
    users: Arc<PgUserRepository>,
    sessions: Arc<PgSessionRepository>,
    audit_logs: Arc<PgAuditLogRepository>,
    catalog: Arc<PgCatalogRepository>,
    foundation: Arc<PgFoundationRepository>,
    openings: Arc<PgOpeningRepository>,
}

impl PgRepositories {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self {
            products: Arc::new(PgProductRepository::new(pool.clone())),
            warehouses: Arc::new(PgWarehouseRepository::new(pool.clone())),
            partners: Arc::new(PgPartnerRepository::new(pool.clone())),
            purchase_orders: Arc::new(PgPurchaseOrderRepository::new(pool.clone())),
            sales_orders: Arc::new(PgSalesOrderRepository::new(pool.clone())),
            stock: Arc::new(PgStockRepository::new(pool.clone())),
            users: Arc::new(PgUserRepository::new(pool.clone())),
            sessions: Arc::new(PgSessionRepository::new(pool.clone())),
            audit_logs: Arc::new(PgAuditLogRepository::new(pool.clone())),
            catalog: Arc::new(PgCatalogRepository::new(pool.clone())),
            foundation: Arc::new(PgFoundationRepository::new(pool.clone())),
            openings: Arc::new(PgOpeningRepository::new(pool.clone())),
            pool,
        }
    }
}

impl PgRepositories {
    pub fn product_repository(&self) -> Arc<dyn ProductRepository> {
        self.products.clone()
    }

    pub fn warehouse_repository(&self) -> Arc<dyn WarehouseRepository> {
        self.warehouses.clone()
    }

    pub fn partner_repository(&self) -> Arc<dyn PartnerRepository> {
        self.partners.clone()
    }

    pub fn purchase_order_repository(&self) -> Arc<dyn PurchaseOrderRepository> {
        self.purchase_orders.clone()
    }

    pub fn sales_order_repository(&self) -> Arc<dyn SalesOrderRepository> {
        self.sales_orders.clone()
    }

    pub fn stock_repository(&self) -> Arc<dyn StockRepository> {
        self.stock.clone()
    }

    pub fn user_repository(&self) -> Arc<dyn UserRepository> {
        self.users.clone()
    }

    pub fn session_repository(&self) -> Arc<dyn SessionRepository> {
        self.sessions.clone()
    }

    pub fn audit_log_repository(&self) -> Arc<dyn AuditLogRepository> {
        self.audit_logs.clone()
    }

    pub fn catalog_repository(&self) -> Arc<dyn CatalogRepository> {
        self.catalog.clone()
    }

    pub fn foundation_repository(&self) -> Arc<dyn FoundationRepository> {
        self.foundation.clone()
    }

    pub fn opening_repository(&self) -> Arc<dyn OpeningRepository> {
        self.openings.clone()
    }
}

impl RepositoryBundle for PgRepositories {
    fn products(&self) -> &dyn ProductRepository {
        self.products.as_ref()
    }

    fn warehouses(&self) -> &dyn WarehouseRepository {
        self.warehouses.as_ref()
    }

    fn partners(&self) -> &dyn PartnerRepository {
        self.partners.as_ref()
    }

    fn purchase_orders(&self) -> &dyn PurchaseOrderRepository {
        self.purchase_orders.as_ref()
    }

    fn sales_orders(&self) -> &dyn SalesOrderRepository {
        self.sales_orders.as_ref()
    }

    fn stock(&self) -> &dyn StockRepository {
        self.stock.as_ref()
    }

    fn users(&self) -> &dyn UserRepository {
        self.users.as_ref()
    }

    fn sessions(&self) -> &dyn SessionRepository {
        self.sessions.as_ref()
    }

    fn audit_logs(&self) -> &dyn AuditLogRepository {
        self.audit_logs.as_ref()
    }

    fn catalog(&self) -> &dyn CatalogRepository {
        self.catalog.as_ref()
    }

    fn foundation(&self) -> &dyn FoundationRepository {
        self.foundation.as_ref()
    }

    fn openings(&self) -> &dyn OpeningRepository {
        self.openings.as_ref()
    }
}
