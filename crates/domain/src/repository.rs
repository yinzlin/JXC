use async_trait::async_trait;

use std::collections::BTreeSet;

use crate::{
    Alias, AliasId, AuditLogId, AuthenticatedUser, Category, CategoryId, CategoryKind,
    CompanyProfile, Department, DepartmentId, DictionaryEntry, DictionaryEntryId, DictionaryType,
    DomainError, Employee, EmployeeId, NameOwnerKind, OpeningInitialization, Partner, PartnerId,
    PartnerRole, Product, ProductBarcode, ProductBarcodeId, ProductId, ProductPartnerLink,
    ProductPartnerLinkId, ProductScaleCode, ProductScaleCodeId, ProductUnit, ProductUnitId,
    PurchaseOrder, PurchaseOrderId, SalesOrder, SalesOrderId, ScaleDevice, ScaleDeviceId, Session,
    SessionId, StockBalance, StockMovement, SystemSetting, TenantId, UnitGroup, UnitGroupId, User,
    UserId, Warehouse, WarehouseId,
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StockScope {
    /// `None` means all warehouses and is reserved for explicitly privileged
    /// system/application callers. `Some(empty)` means no accessible warehouse.
    pub warehouse_ids: Option<BTreeSet<WarehouseId>>,
}

impl StockScope {
    pub fn all() -> Self {
        Self {
            warehouse_ids: None,
        }
    }

    pub fn restricted(ids: impl IntoIterator<Item = WarehouseId>) -> Self {
        Self {
            warehouse_ids: Some(ids.into_iter().collect()),
        }
    }
}

#[async_trait]
pub trait StockRepository: Send + Sync {
    async fn list_balances(
        &self,
        tenant_id: TenantId,
        warehouse_id: Option<WarehouseId>,
        product_id: Option<ProductId>,
        scope: &StockScope,
        pagination: Pagination,
    ) -> Result<Page<StockBalance>, DomainError>;
    async fn list_movements(
        &self,
        tenant_id: TenantId,
        warehouse_id: Option<WarehouseId>,
        product_id: Option<ProductId>,
        scope: &StockScope,
        pagination: Pagination,
    ) -> Result<Page<StockMovement>, DomainError>;
}

#[derive(Debug, Clone, Default)]
pub struct CatalogQuery {
    pub keyword: Option<String>,
    pub category_id: Option<CategoryId>,
    pub include_descendants: bool,
    pub roles: Option<BTreeSet<PartnerRole>>,
}

#[async_trait]
pub trait CatalogRepository: Send + Sync {
    async fn categories(
        &self,
        tenant_id: TenantId,
        kind: CategoryKind,
    ) -> Result<Vec<Category>, DomainError>;
    async fn category(
        &self,
        tenant_id: TenantId,
        id: CategoryId,
    ) -> Result<Option<Category>, DomainError>;
    async fn units(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Vec<ProductUnit>, DomainError>;
    async fn unit(
        &self,
        tenant_id: TenantId,
        id: ProductUnitId,
    ) -> Result<Option<ProductUnit>, DomainError>;
    async fn barcodes(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Vec<ProductBarcode>, DomainError>;
    async fn barcode(
        &self,
        tenant_id: TenantId,
        id: ProductBarcodeId,
    ) -> Result<Option<ProductBarcode>, DomainError>;
    async fn active_barcode_by_code(
        &self,
        tenant_id: TenantId,
        code_value: &str,
    ) -> Result<Option<ProductBarcode>, DomainError>;
    async fn barcode_by_code(
        &self,
        tenant_id: TenantId,
        code_value: &str,
    ) -> Result<Option<ProductBarcode>, DomainError>;
    async fn product_sku_binding(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Option<crate::ProductSkuBinding>, DomainError>;
    async fn all_barcodes_with_sku(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<(ProductBarcode, String)>, DomainError>;
    async fn alias(&self, tenant_id: TenantId, id: AliasId) -> Result<Option<Alias>, DomainError>;
    async fn alias_by_sort_order(
        &self,
        tenant_id: TenantId,
        owner_kind: NameOwnerKind,
        owner_id: uuid::Uuid,
        sort_order: i32,
    ) -> Result<Option<Alias>, DomainError>;
    async fn display_alias(
        &self,
        tenant_id: TenantId,
        owner_kind: NameOwnerKind,
        owner_id: uuid::Uuid,
    ) -> Result<Option<Alias>, DomainError>;
    async fn aliases(
        &self,
        tenant_id: TenantId,
        owner_kind: NameOwnerKind,
        owner_id: uuid::Uuid,
        goods_id: Option<crate::GoodsId>,
        pagination: Pagination,
    ) -> Result<Page<Alias>, DomainError>;
    async fn product_partner_link(
        &self,
        tenant_id: TenantId,
        id: ProductPartnerLinkId,
    ) -> Result<Option<ProductPartnerLink>, DomainError>;
    async fn product_partner_links(
        &self,
        tenant_id: TenantId,
        product_id: Option<ProductId>,
        partner_id: Option<PartnerId>,
        role: Option<PartnerRole>,
        pagination: Pagination,
    ) -> Result<Page<ProductPartnerLink>, DomainError>;
    async fn product_partner_link_for_order(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
        partner_id: PartnerId,
        role: PartnerRole,
    ) -> Result<Option<ProductPartnerLink>, DomainError>;
    async fn search_products(
        &self,
        tenant_id: TenantId,
        query: &CatalogQuery,
        pagination: Pagination,
    ) -> Result<Page<Product>, DomainError>;
    async fn search_partners(
        &self,
        tenant_id: TenantId,
        query: &CatalogQuery,
        pagination: Pagination,
    ) -> Result<Page<Partner>, DomainError>;
    async fn search_warehouses(
        &self,
        tenant_id: TenantId,
        query: &CatalogQuery,
        pagination: Pagination,
    ) -> Result<Page<Warehouse>, DomainError>;
}

#[async_trait]
pub trait ScaleRepository: Send + Sync {
    async fn devices(&self, tenant_id: TenantId) -> Result<Vec<ScaleDevice>, DomainError>;
    async fn device(
        &self,
        tenant_id: TenantId,
        id: ScaleDeviceId,
    ) -> Result<Option<ScaleDevice>, DomainError>;
    async fn device_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<ScaleDevice>, DomainError>;
    async fn product_scale_codes(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Vec<ProductScaleCode>, DomainError>;
    async fn product_scale_code(
        &self,
        tenant_id: TenantId,
        id: ProductScaleCodeId,
    ) -> Result<Option<ProductScaleCode>, DomainError>;
    async fn scale_code_by_plu(
        &self,
        tenant_id: TenantId,
        scale_device_id: ScaleDeviceId,
        plu: &str,
    ) -> Result<Option<ProductScaleCode>, DomainError>;
}

#[async_trait]
pub trait FoundationRepository: Send + Sync {
    async fn company(&self, tenant_id: TenantId) -> Result<Option<CompanyProfile>, DomainError>;
    async fn departments(&self, tenant_id: TenantId) -> Result<Vec<Department>, DomainError>;
    async fn department(
        &self,
        tenant_id: TenantId,
        id: DepartmentId,
    ) -> Result<Option<Department>, DomainError>;
    async fn employees(&self, tenant_id: TenantId) -> Result<Vec<Employee>, DomainError>;
    async fn employee(
        &self,
        tenant_id: TenantId,
        id: EmployeeId,
    ) -> Result<Option<Employee>, DomainError>;
    async fn unit_groups(&self, tenant_id: TenantId) -> Result<Vec<UnitGroup>, DomainError>;
    async fn unit_group(
        &self,
        tenant_id: TenantId,
        id: UnitGroupId,
    ) -> Result<Option<UnitGroup>, DomainError>;
    async fn unit_group_units(
        &self,
        tenant_id: TenantId,
        unit_group_id: UnitGroupId,
    ) -> Result<Vec<crate::UnitGroupUnit>, DomainError>;
    async fn dictionary_entries(
        &self,
        tenant_id: TenantId,
        dictionary_type: Option<DictionaryType>,
    ) -> Result<Vec<DictionaryEntry>, DomainError>;
    async fn dictionary_entry(
        &self,
        tenant_id: TenantId,
        id: DictionaryEntryId,
    ) -> Result<Option<DictionaryEntry>, DomainError>;
    async fn settings(&self, tenant_id: TenantId) -> Result<Vec<SystemSetting>, DomainError>;
    async fn food_product_profiles(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<crate::FoodProductProfile>, DomainError>;
    async fn food_product_profile(
        &self,
        tenant_id: TenantId,
        product_id: crate::ProductId,
    ) -> Result<Option<crate::FoodProductProfile>, DomainError>;
}

#[async_trait]
pub trait OpeningRepository: Send + Sync {
    async fn latest(
        &self,
        tenant_id: TenantId,
    ) -> Result<Option<OpeningInitialization>, DomainError>;
}

#[async_trait]
pub trait UserRepository: Send + Sync {
    async fn create(&self, user: &User) -> Result<(), DomainError>;
    async fn update_password(
        &self,
        user_id: UserId,
        password_hash: &str,
    ) -> Result<(), DomainError>;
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
    async fn delete_for_user(&self, user_id: UserId) -> Result<u64, DomainError>;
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

/// 价格策略查询仓储
#[async_trait]
pub trait PriceStrategyRepository: Send + Sync {
    async fn create(&self, strategy: &crate::PriceStrategy) -> Result<(), DomainError>;
    async fn update(&self, strategy: &crate::PriceStrategy) -> Result<(), DomainError>;
    async fn delete(
        &self,
        tenant_id: TenantId,
        id: crate::PriceStrategyId,
    ) -> Result<(), DomainError>;
    async fn find(
        &self,
        tenant_id: TenantId,
        id: crate::PriceStrategyId,
    ) -> Result<Option<crate::PriceStrategy>, DomainError>;
    async fn list(
        &self,
        tenant_id: TenantId,
        kind: Option<crate::PriceStrategyKind>,
        product_id: Option<crate::ProductId>,
        sku_id: Option<crate::SkuId>,
        partner_id: Option<crate::PartnerId>,
        pagination: Pagination,
    ) -> Result<Page<crate::PriceStrategy>, DomainError>;
}
