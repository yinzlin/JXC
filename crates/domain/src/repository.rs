use async_trait::async_trait;

use crate::{
    AuditLogId, AuthenticatedUser, DomainError, Partner, PartnerId, Product, ProductId,
    PurchaseOrder, PurchaseOrderId, SalesOrder, SalesOrderId, Session, SessionId, StockBalance,
    StockMovement, TenantId, User, UserId, Warehouse, WarehouseId,
};

#[derive(Debug, Clone, Copy)]
pub struct Pagination {
    pub limit: i64,
    pub offset: i64,
}

impl Default for Pagination {
    fn default() -> Self {
        Self {
            limit: 50,
            offset: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: i64,
}

#[async_trait]
pub trait ProductRepository: Send + Sync {
    async fn create(&self, product: &Product) -> Result<(), DomainError>;
    async fn update(&self, product: &Product) -> Result<(), DomainError>;
    async fn find(
        &self,
        tenant_id: TenantId,
        id: ProductId,
    ) -> Result<Option<Product>, DomainError>;
    async fn find_by_sku(
        &self,
        tenant_id: TenantId,
        sku: &str,
    ) -> Result<Option<Product>, DomainError>;
    async fn list(
        &self,
        tenant_id: TenantId,
        keyword: Option<&str>,
        pagination: Pagination,
    ) -> Result<Page<Product>, DomainError>;
}

#[async_trait]
pub trait WarehouseRepository: Send + Sync {
    async fn create(&self, warehouse: &Warehouse) -> Result<(), DomainError>;
    async fn update(&self, warehouse: &Warehouse) -> Result<(), DomainError>;
    async fn find(
        &self,
        tenant_id: TenantId,
        id: WarehouseId,
    ) -> Result<Option<Warehouse>, DomainError>;
    async fn list(
        &self,
        tenant_id: TenantId,
        keyword: Option<&str>,
        pagination: Pagination,
    ) -> Result<Page<Warehouse>, DomainError>;
}

#[async_trait]
pub trait PartnerRepository: Send + Sync {
    async fn create(&self, partner: &Partner) -> Result<(), DomainError>;
    async fn update(&self, partner: &Partner) -> Result<(), DomainError>;
    async fn find(
        &self,
        tenant_id: TenantId,
        id: PartnerId,
    ) -> Result<Option<Partner>, DomainError>;
    async fn list(
        &self,
        tenant_id: TenantId,
        kind: Option<crate::PartnerKind>,
        keyword: Option<&str>,
        pagination: Pagination,
    ) -> Result<Page<Partner>, DomainError>;
}

#[async_trait]
pub trait PurchaseOrderRepository: Send + Sync {
    async fn create(&self, order: &PurchaseOrder) -> Result<(), DomainError>;
    async fn update(&self, order: &PurchaseOrder) -> Result<(), DomainError>;
    async fn find(
        &self,
        tenant_id: TenantId,
        id: PurchaseOrderId,
    ) -> Result<Option<PurchaseOrder>, DomainError>;
    async fn list(
        &self,
        tenant_id: TenantId,
        pagination: Pagination,
    ) -> Result<Page<PurchaseOrder>, DomainError>;
}

#[async_trait]
pub trait SalesOrderRepository: Send + Sync {
    async fn create(&self, order: &SalesOrder) -> Result<(), DomainError>;
    async fn update(&self, order: &SalesOrder) -> Result<(), DomainError>;
    async fn find(
        &self,
        tenant_id: TenantId,
        id: SalesOrderId,
    ) -> Result<Option<SalesOrder>, DomainError>;
    async fn list(
        &self,
        tenant_id: TenantId,
        pagination: Pagination,
    ) -> Result<Page<SalesOrder>, DomainError>;
}

#[async_trait]
pub trait StockRepository: Send + Sync {
    async fn list_balances(
        &self,
        tenant_id: TenantId,
        warehouse_id: Option<WarehouseId>,
        product_id: Option<ProductId>,
        pagination: Pagination,
    ) -> Result<Page<StockBalance>, DomainError>;
    async fn list_movements(
        &self,
        tenant_id: TenantId,
        warehouse_id: Option<WarehouseId>,
        product_id: Option<ProductId>,
        pagination: Pagination,
    ) -> Result<Page<StockMovement>, DomainError>;
}

#[async_trait]
pub trait UserRepository: Send + Sync {
    async fn create(&self, user: &User) -> Result<(), DomainError>;
    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, DomainError>;
    async fn find_by_username(&self, username: &str) -> Result<Option<User>, DomainError>;
    async fn count(&self) -> Result<i64, DomainError>;
}

#[async_trait]
pub trait SessionRepository: Send + Sync {
    async fn create(&self, session: &Session) -> Result<(), DomainError>;
    async fn find_by_token_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<AuthenticatedUser>, DomainError>;
    async fn delete(&self, id: SessionId) -> Result<(), DomainError>;
    async fn delete_expired(&self) -> Result<u64, DomainError>;
}

#[async_trait]
pub trait AuditLogRepository: Send + Sync {
    /// 追加审计记录；参数与不可变审计字段一一对应。
    #[allow(clippy::too_many_arguments)]
    async fn append(
        &self,
        id: AuditLogId,
        tenant_id: Option<TenantId>,
        user_id: Option<UserId>,
        action: &str,
        object_type: &str,
        object_id: Option<&str>,
        detail: serde_json::Value,
    ) -> Result<(), DomainError>;
}
