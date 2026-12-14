use async_trait::async_trait;
use rust_decimal::Decimal;

use jxc_domain::{
    Alias, AliasId, Category, CategoryId, CategoryKind, CompanyProfile, Department,
    DictionaryEntry, DomainError, DomainEvent, Employee, FoundationRepository, GoodsSyncField,
    NameOwnerKind, OpeningInitialization, Page, Pagination, Partner, PartnerId, Product,
    ProductBarcode, ProductId, ProductPartnerLink, ProductPartnerLinkId, ProductScaleCode,
    ProductUnit, ProductUnitId, PurchaseOrder, PurchaseOrderId, ReceiptLine, SalesOrder,
    SalesOrderId, ScaleDevice, ShipmentLine, StockBalance, SystemSetting, TenantId, UnitGroup,
    User, UserId, Warehouse, WarehouseId,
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
    ) -> Result<PurchaseOrder, AppError>;
    async fn submit(
        &self,
        tenant_id: TenantId,
        order_id: PurchaseOrderId,
        idempotency_key: &str,
    ) -> Result<PurchaseOrder, AppError>;
    async fn cancel(
        &self,
        tenant_id: TenantId,
        order_id: PurchaseOrderId,
        idempotency_key: &str,
    ) -> Result<PurchaseOrder, AppError>;
    async fn receive(
        &self,
        tenant_id: TenantId,
        order_id: PurchaseOrderId,
        receipts: &[ReceiptLine],
        idempotency_key: &str,
    ) -> Result<PurchaseOrder, AppError>;
    async fn close_short(
        &self,
        tenant_id: TenantId,
        order_id: PurchaseOrderId,
        operator: UserId,
        reason: &str,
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
    ) -> Result<SalesOrder, AppError>;
    async fn submit(
        &self,
        tenant_id: TenantId,
        order_id: SalesOrderId,
        idempotency_key: &str,
    ) -> Result<SalesOrder, AppError>;
    async fn cancel(
        &self,
        tenant_id: TenantId,
        order_id: SalesOrderId,
        idempotency_key: &str,
    ) -> Result<SalesOrder, AppError>;
    async fn ship(
        &self,
        tenant_id: TenantId,
        order_id: SalesOrderId,
        shipments: &[ShipmentLine],
        idempotency_key: &str,
    ) -> Result<SalesOrder, AppError>;
}

#[async_trait]
#[allow(clippy::too_many_arguments)]
pub trait InventoryWritePort: Send + Sync {
    async fn adjust(
        &self,
        tenant_id: TenantId,
        warehouse_id: WarehouseId,
        product_id: ProductId,
        quantity: Decimal,
        unit_id: Option<ProductUnitId>,
        note: Option<String>,
        idempotency_key: &str,
    ) -> Result<StockBalance, AppError>;
}

#[async_trait]
pub trait MasterDataWritePort: Send + Sync {
    async fn create_product(
        &self,
        product: &Product,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<Product, AppError>;
    async fn update_product(
        &self,
        product: &Product,
        changed_by: Option<UserId>,
        sync_to_goods: bool,
        sync_fields: Option<&[GoodsSyncField]>,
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
        changed_by: Option<UserId>,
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
        changed_by: Option<UserId>,
        idempotency_key: &str,
    ) -> Result<Partner, AppError>;
}

#[async_trait]
pub trait CategoryWritePort: Send + Sync {
    async fn create(
        &self,
        category: &Category,
        idempotency_key: &str,
    ) -> Result<Category, AppError>;
    async fn update(
        &self,
        category: &Category,
        idempotency_key: &str,
    ) -> Result<Category, AppError>;
    async fn delete(
        &self,
        tenant_id: TenantId,
        kind: CategoryKind,
        id: CategoryId,
        idempotency_key: &str,
    ) -> Result<(), AppError>;
    async fn reorder(
        &self,
        tenant_id: TenantId,
        kind: CategoryKind,
        category_id: CategoryId,
        sibling_id: CategoryId,
        idempotency_key: &str,
    ) -> Result<Vec<Category>, AppError>;
}

#[async_trait]
pub trait ProductUnitWritePort: Send + Sync {
    async fn create(
        &self,
        unit: &ProductUnit,
        idempotency_key: &str,
    ) -> Result<ProductUnit, AppError>;
    async fn update(
        &self,
        unit: &ProductUnit,
        idempotency_key: &str,
    ) -> Result<ProductUnit, AppError>;
}

#[async_trait]
pub trait NamingWritePort: Send + Sync {
    async fn create_alias(
        &self,
        alias: &Alias,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<Alias, AppError>;
    async fn update_alias(
        &self,
        alias: &Alias,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<Alias, AppError>;
    async fn delete_alias(
        &self,
        tenant_id: TenantId,
        id: AliasId,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<(), AppError>;
    async fn set_display_alias(
        &self,
        tenant_id: TenantId,
        owner_kind: NameOwnerKind,
        owner_id: uuid::Uuid,
        alias_id: Option<AliasId>,
        idempotency_key: &str,
    ) -> Result<(), AppError>;
}

#[async_trait]
pub trait ProductBarcodeWritePort: Send + Sync {
    async fn create_barcode(
        &self,
        barcode: &ProductBarcode,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<ProductBarcode, AppError>;
    async fn update_barcode(
        &self,
        barcode: &ProductBarcode,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<ProductBarcode, AppError>;
    async fn delete_barcode(
        &self,
        tenant_id: TenantId,
        barcode_id: jxc_domain::ProductBarcodeId,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<(), AppError>;
    async fn import_barcodes(
        &self,
        tenant_id: TenantId,
        barcodes: &[ProductBarcode],
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<bool, AppError>;
}

#[async_trait]
pub trait ScaleWritePort: Send + Sync {
    async fn create_device(
        &self,
        device: &ScaleDevice,
        idempotency_key: &str,
    ) -> Result<ScaleDevice, AppError>;
    async fn update_device(
        &self,
        device: &ScaleDevice,
        idempotency_key: &str,
    ) -> Result<ScaleDevice, AppError>;
    async fn delete_device(
        &self,
        tenant_id: TenantId,
        device_id: jxc_domain::ScaleDeviceId,
        idempotency_key: &str,
    ) -> Result<(), AppError>;
    async fn create_product_scale_code(
        &self,
        code: &ProductScaleCode,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<ProductScaleCode, AppError>;
    async fn update_product_scale_code(
        &self,
        code: &ProductScaleCode,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<ProductScaleCode, AppError>;
    async fn delete_product_scale_code(
        &self,
        tenant_id: TenantId,
        code_id: jxc_domain::ProductScaleCodeId,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<(), AppError>;
}

#[async_trait]
pub trait ProductPartnerLinkWritePort: Send + Sync {
    async fn create(
        &self,
        link: &ProductPartnerLink,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<ProductPartnerLink, AppError>;
    async fn update(
        &self,
        link: &ProductPartnerLink,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<ProductPartnerLink, AppError>;
    async fn delete(
        &self,
        tenant_id: TenantId,
        id: ProductPartnerLinkId,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<(), AppError>;
}

pub trait CatalogWritePort:
    CategoryWritePort
    + ProductUnitWritePort
    + NamingWritePort
    + ProductBarcodeWritePort
    + ProductPartnerLinkWritePort
{
}

#[async_trait]
pub trait PriceStrategyWritePort: Send + Sync {
    /// 返回实际持久化的实体；幂等重放时返回首次写入的实体，避免调用方拿到未落库的对象。
    async fn create_strategy(
        &self,
        strategy: &jxc_domain::PriceStrategy,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<jxc_domain::PriceStrategy, AppError>;
    async fn update_strategy(
        &self,
        strategy: &jxc_domain::PriceStrategy,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<jxc_domain::PriceStrategy, AppError>;
    async fn delete_strategy(
        &self,
        tenant_id: TenantId,
        id: jxc_domain::PriceStrategyId,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<(), AppError>;
}

impl<T> CatalogWritePort for T where
    T: CategoryWritePort
        + ProductUnitWritePort
        + NamingWritePort
        + ProductBarcodeWritePort
        + ProductPartnerLinkWritePort
{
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

#[async_trait]
pub trait FoundationWritePort: Send + Sync {
    async fn save_company(
        &self,
        company: &CompanyProfile,
        idempotency_key: &str,
    ) -> Result<CompanyProfile, AppError>;
    async fn save_department(
        &self,
        department: &Department,
        is_create: bool,
        idempotency_key: &str,
    ) -> Result<Department, AppError>;
    async fn save_employee(
        &self,
        employee: &Employee,
        is_create: bool,
        idempotency_key: &str,
    ) -> Result<Employee, AppError>;
    async fn save_unit_group(
        &self,
        group: &UnitGroup,
        units: &[jxc_domain::UnitGroupUnit],
        is_create: bool,
        idempotency_key: &str,
    ) -> Result<(UnitGroup, Vec<jxc_domain::UnitGroupUnit>), AppError>;
    async fn save_dictionary_entry(
        &self,
        entry: &DictionaryEntry,
        is_create: bool,
        idempotency_key: &str,
    ) -> Result<DictionaryEntry, AppError>;
    async fn save_setting(
        &self,
        setting: &SystemSetting,
        idempotency_key: &str,
    ) -> Result<SystemSetting, AppError>;
    async fn save_food_product_profile(
        &self,
        profile: &jxc_domain::FoodProductProfile,
        idempotency_key: &str,
    ) -> Result<jxc_domain::FoodProductProfile, AppError>;
}

#[async_trait]
pub trait OpeningWritePort: Send + Sync {
    async fn initialize(
        &self,
        initialization: &OpeningInitialization,
        idempotency_key: &str,
    ) -> Result<OpeningInitialization, AppError>;
}

pub struct DefaultDocumentNumberGenerator;

impl DocumentNumberGenerator for DefaultDocumentNumberGenerator {
    fn next_purchase(&self, tenant_id: TenantId) -> String {
        let suffix = uuid::Uuid::now_v7().simple().to_string();
        format!(
            "PO-{}-{}",
            &tenant_id.to_string()[..8],
            suffix[20..32].to_uppercase()
        )
    }

    fn next_sales(&self, tenant_id: TenantId) -> String {
        let suffix = uuid::Uuid::now_v7().simple().to_string();
        format!(
            "SO-{}-{}",
            &tenant_id.to_string()[..8],
            suffix[20..32].to_uppercase()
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
    fn catalog(&self) -> &dyn jxc_domain::CatalogRepository;
    fn foundation(&self) -> &dyn FoundationRepository;
    fn openings(&self) -> &dyn jxc_domain::OpeningRepository;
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
        if let Some(kind) = expected_kind {
            let role = jxc_domain::PartnerRole::from_kind(kind);
            if !partner.has_role(role) {
                return Err(AppError::from(DomainError::validation(
                    "往来单位角色不匹配",
                )));
            }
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

pub type RepoPage<T> = Page<T>;

pub fn category_table(kind: CategoryKind) -> &'static str {
    match kind {
        CategoryKind::Product => "product_categories",
        CategoryKind::Partner => "partner_categories",
        CategoryKind::Warehouse => "warehouse_categories",
    }
}

pub fn naming_tables(kind: NameOwnerKind) -> &'static str {
    match kind {
        NameOwnerKind::Product => "product_aliases",
        NameOwnerKind::Partner => "partner_aliases",
        NameOwnerKind::Warehouse => "warehouse_aliases",
    }
}

/// 只有商品别名表关联 goods；其他所有者以 NULL 保持统一读取结构。
/// `qualifier` 只能是调用方写死的表名或短别名，不接受终端用户输入。
pub fn naming_goods_column(kind: NameOwnerKind, qualifier: &str) -> String {
    match kind {
        NameOwnerKind::Product if qualifier.is_empty() => "goods_id".into(),
        NameOwnerKind::Product => format!("{qualifier}.goods_id"),
        NameOwnerKind::Partner | NameOwnerKind::Warehouse => "NULL AS goods_id".into(),
    }
}
