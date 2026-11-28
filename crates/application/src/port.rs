use async_trait::async_trait;
use rust_decimal::Decimal;
use serde_json::Value;

use jxc_domain::{
    DomainError, DomainEvent, Page, Pagination, Partner, PartnerId, Product, ProductId,
    PurchaseOrder, PurchaseOrderId, PurchaseOrderStatus, ReceiptLine, SalesOrder, SalesOrderId,
    SalesOrderStatus, ShipmentLine, StockBalance, TenantId, User, Warehouse, WarehouseId,
};

use crate::AppError;

#[async_trait]
pub trait PasswordHasher: Send + Sync {
    fn hash(&self, password: &str) -> Result<String, AppError>;
    fn verify(&self, password: &str, hash: &str) -> Result<bool, AppError>;
}

/// 数据库就绪检查端口；具体 SQL 由基础设施适配器实现。
#[async_trait]
pub trait DatabaseHealth: Send + Sync {
    async fn ping(&self) -> Result<(), AppError>;
}

/// 数据库迁移端口；不同数据库使用各自的嵌入式迁移集。
#[async_trait]
pub trait Migrator: Send + Sync {
    async fn migrate(&self) -> Result<(), AppError>;
}

/// 空库管理员初始化端口；由数据库适配器保证并发安全。
#[async_trait]
pub trait AdminBootstrap: Send + Sync {
    async fn bootstrap_if_empty(
        &self,
        tenant_id: TenantId,
        tenant_name: &str,
        user: &User,
    ) -> Result<(), AppError>;
}

/// 跨实例或进程内限流存储端口。
#[async_trait]
pub trait RateLimitStore: Send + Sync {
    async fn increment(&self, key: &str, limit: u32) -> Result<bool, AppError>;
}

pub trait DocumentNumberGenerator: Send + Sync {
    fn next_purchase(&self, tenant_id: TenantId) -> String;
    fn next_sales(&self, tenant_id: TenantId) -> String;
}

/// 行业扩展可覆盖单据价格解析；默认实现只接受非负定点数。
pub trait PriceStrategy: Send + Sync {
    fn resolve(&self, requested: Decimal) -> Result<Decimal, AppError>;
}

pub struct DefaultPriceStrategy;

impl PriceStrategy for DefaultPriceStrategy {
    fn resolve(&self, requested: Decimal) -> Result<Decimal, AppError> {
        if requested < Decimal::ZERO {
            return Err(AppError::from(DomainError::validation("单价不能小于 0")));
        }
        Ok(requested)
    }
}

/// 库存计价扩展点；首版默认按数量与单位成本做精确乘法，不引入财务成本核算。
pub trait InventoryValuationStrategy: Send + Sync {
    fn value(&self, quantity: Decimal, unit_cost: Decimal) -> Result<Decimal, AppError>;
}

pub struct DefaultInventoryValuationStrategy;

impl InventoryValuationStrategy for DefaultInventoryValuationStrategy {
    fn value(&self, quantity: Decimal, unit_cost: Decimal) -> Result<Decimal, AppError> {
        if quantity < Decimal::ZERO || unit_cost < Decimal::ZERO {
            return Err(AppError::from(DomainError::validation(
                "库存计价数量和单位成本不能小于 0",
            )));
        }
        quantity
            .checked_mul(unit_cost)
            .ok_or_else(|| AppError::from(DomainError::validation("库存计价金额超出范围")))
    }
}

#[async_trait]
pub trait PurchaseOrderWritePort: Send + Sync {
    async fn create(
        &self,
        order: &PurchaseOrder,
        event: &DomainEvent,
        idempotency_key: &str,
    ) -> Result<(), AppError>;
    async fn update(
        &self,
        order: &PurchaseOrder,
        expected_status: PurchaseOrderStatus,
        idempotency_key: &str,
    ) -> Result<(), AppError>;
    async fn receive(
        &self,
        tenant_id: TenantId,
        order_id: PurchaseOrderId,
        receipts: &[ReceiptLine],
        idempotency_key: &str,
    ) -> Result<PurchaseOrder, AppError>;
}

#[async_trait]
pub trait SalesOrderWritePort: Send + Sync {
    async fn create(
        &self,
        order: &SalesOrder,
        event: &DomainEvent,
        idempotency_key: &str,
    ) -> Result<(), AppError>;
    async fn update(
        &self,
        order: &SalesOrder,
        expected_status: SalesOrderStatus,
        idempotency_key: &str,
    ) -> Result<(), AppError>;
    async fn ship(
        &self,
        tenant_id: TenantId,
        order_id: SalesOrderId,
        shipments: &[ShipmentLine],
        idempotency_key: &str,
    ) -> Result<SalesOrder, AppError>;
}

#[async_trait]
pub trait InventoryWritePort: Send + Sync {
    async fn adjust(
        &self,
        tenant_id: TenantId,
        warehouse_id: WarehouseId,
        product_id: ProductId,
        quantity: Decimal,
        note: Option<String>,
        idempotency_key: &str,
    ) -> Result<StockBalance, AppError>;
}

#[async_trait]
pub trait MasterDataWritePort: Send + Sync {
    async fn create_product(
        &self,
        product: &Product,
        idempotency_key: &str,
    ) -> Result<Product, AppError>;
    async fn update_product(
        &self,
        product: &Product,
        idempotency_key: &str,
    ) -> Result<Product, AppError>;
    async fn create_warehouse(
        &self,
        warehouse: &Warehouse,
        idempotency_key: &str,
    ) -> Result<Warehouse, AppError>;
    async fn update_warehouse(
        &self,
        warehouse: &Warehouse,
        idempotency_key: &str,
    ) -> Result<Warehouse, AppError>;
    async fn create_partner(
        &self,
        partner: &Partner,
        idempotency_key: &str,
    ) -> Result<Partner, AppError>;
    async fn update_partner(
        &self,
        partner: &Partner,
        idempotency_key: &str,
    ) -> Result<Partner, AppError>;
}

#[async_trait]
pub trait MasterDataValidationPort: Send + Sync {
    async fn validate_product(
        &self,
        tenant_id: TenantId,
        id: ProductId,
    ) -> Result<Product, AppError>;
    async fn validate_warehouse(
        &self,
        tenant_id: TenantId,
        id: WarehouseId,
    ) -> Result<Warehouse, AppError>;
    async fn validate_partner(
        &self,
        tenant_id: TenantId,
        id: PartnerId,
        expected_kind: Option<jxc_domain::PartnerKind>,
    ) -> Result<Partner, AppError>;
}

pub struct DefaultDocumentNumberGenerator;

impl DocumentNumberGenerator for DefaultDocumentNumberGenerator {
    fn next_purchase(&self, tenant_id: TenantId) -> String {
        let suffix = uuid::Uuid::new_v4().simple().to_string();
        format!(
            "PO-{}-{}",
            &tenant_id.to_string()[..8],
            suffix[..8].to_uppercase()
        )
    }

    fn next_sales(&self, tenant_id: TenantId) -> String {
        let suffix = uuid::Uuid::new_v4().simple().to_string();
        format!(
            "SO-{}-{}",
            &tenant_id.to_string()[..8],
            suffix[..8].to_uppercase()
        )
    }
}

pub trait RepositoryBundle: Send + Sync {
    fn products(&self) -> &dyn jxc_domain::ProductRepository;
    fn warehouses(&self) -> &dyn jxc_domain::WarehouseRepository;
    fn partners(&self) -> &dyn jxc_domain::PartnerRepository;
    fn purchase_orders(&self) -> &dyn jxc_domain::PurchaseOrderRepository;
    fn sales_orders(&self) -> &dyn jxc_domain::SalesOrderRepository;
    fn stock(&self) -> &dyn jxc_domain::StockRepository;
    fn users(&self) -> &dyn jxc_domain::UserRepository;
    fn sessions(&self) -> &dyn jxc_domain::SessionRepository;
    fn audit_logs(&self) -> &dyn jxc_domain::AuditLogRepository;
}

/// 默认基础资料校验策略：从租户感知仓储读取，并拒绝停用或类型不匹配的资料。
/// 行业扩展可以实现 `MasterDataValidationPort` 替换该校验规则。
pub struct DefaultMasterDataValidation<R> {
    pub repositories: R,
}

#[async_trait]
impl<R: RepositoryBundle> MasterDataValidationPort for DefaultMasterDataValidation<R> {
    async fn validate_product(
        &self,
        tenant_id: TenantId,
        id: ProductId,
    ) -> Result<Product, AppError> {
        let product = self
            .repositories
            .products()
            .find(tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::validation("商品不存在或不属于当前租户")))?;
        if !product.active {
            return Err(AppError::from(DomainError::validation("商品已停用")));
        }
        Ok(product)
    }

    async fn validate_warehouse(
        &self,
        tenant_id: TenantId,
        id: WarehouseId,
    ) -> Result<Warehouse, AppError> {
        let warehouse = self
            .repositories
            .warehouses()
            .find(tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::validation("仓库不存在或不属于当前租户")))?;
        if !warehouse.active {
            return Err(AppError::from(DomainError::validation("仓库已停用")));
        }
        Ok(warehouse)
    }

    async fn validate_partner(
        &self,
        tenant_id: TenantId,
        id: PartnerId,
        expected_kind: Option<jxc_domain::PartnerKind>,
    ) -> Result<Partner, AppError> {
        let partner = self
            .repositories
            .partners()
            .find(tenant_id, id)
            .await?
            .ok_or_else(|| {
                AppError::from(DomainError::validation("往来单位不存在或不属于当前租户"))
            })?;
        if !partner.active {
            return Err(AppError::from(DomainError::validation("往来单位已停用")));
        }
        if expected_kind.is_some_and(|kind| partner.kind != kind) {
            return Err(AppError::from(DomainError::validation(
                "往来单位类型不匹配",
            )));
        }
        Ok(partner)
    }
}

pub fn pagination(limit: Option<i64>, offset: Option<i64>) -> Result<Pagination, AppError> {
    let limit = limit.unwrap_or(50);
    let offset = offset.unwrap_or(0);
    if !(1..=200).contains(&limit) || offset < 0 {
        return Err(AppError::Domain(DomainError::validation(
            "limit 必须在 1-200 之间，offset 不能小于 0",
        )));
    }
    Ok(Pagination { limit, offset })
}

pub fn require_admin(role: jxc_domain::Role) -> Result<(), AppError> {
    if role == jxc_domain::Role::Admin {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

pub fn metadata_or_empty(value: Value) -> Result<Value, AppError> {
    let value = if value.is_null() {
        Value::Object(Default::default())
    } else {
        value
    };
    if !value.is_object() {
        return Err(AppError::from(DomainError::validation(
            "扩展元数据必须是 JSON 对象",
        )));
    }
    let size = serde_json::to_vec(&value)
        .map_err(|error| AppError::infrastructure(error.to_string()))?
        .len();
    if size > 16 * 1024 {
        return Err(AppError::from(DomainError::validation(
            "扩展元数据不能超过 16 KiB",
        )));
    }
    Ok(value)
}

pub type RepoPage<T> = Page<T>;
