use async_trait::async_trait;

use crate::{
    ExternalMappingId, Goods, GoodsId, ProductId, Sku, SkuId, SkuUnit, TenantId, UnitId,
    WarehouseId, WarehouseScopeId,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarehouseAccess {
    pub warehouse_id: WarehouseId,
    pub can_read: bool,
    pub can_write: bool,
}

impl WarehouseAccess {
    pub fn effective_read(&self) -> bool {
        self.can_read || self.can_write
    }
}

#[async_trait]
pub trait GoodsRepository: Send + Sync {
    async fn create_goods(&self, goods: &Goods) -> Result<(), crate::DomainError>;
    async fn update_goods(&self, goods: &Goods) -> Result<(), crate::DomainError>;
    async fn find_goods(
        &self,
        tenant_id: TenantId,
        id: GoodsId,
    ) -> Result<Option<Goods>, crate::DomainError>;
    async fn find_goods_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<Goods>, crate::DomainError>;

    async fn create_sku(&self, sku: &Sku) -> Result<(), crate::DomainError>;
    async fn update_sku(&self, sku: &Sku) -> Result<(), crate::DomainError>;
    async fn find_sku(
        &self,
        tenant_id: TenantId,
        id: SkuId,
    ) -> Result<Option<Sku>, crate::DomainError>;
    async fn find_sku_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<Sku>, crate::DomainError>;
    async fn list_skus(
        &self,
        tenant_id: TenantId,
        goods_id: Option<GoodsId>,
    ) -> Result<Vec<Sku>, crate::DomainError>;

    async fn create_sku_unit(&self, unit: &SkuUnit) -> Result<(), crate::DomainError>;
    async fn list_sku_units(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
    ) -> Result<Vec<SkuUnit>, crate::DomainError>;

    async fn bind_product_sku(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
        sku_id: SkuId,
        created_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<ProductSkuBinding, crate::DomainError>;
    async fn list_product_sku_bindings(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<ProductSkuBinding>, crate::DomainError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductSkuBinding {
    pub tenant_id: TenantId,
    pub product_id: ProductId,
    pub sku_id: SkuId,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

#[async_trait]
pub trait WarehouseScopeRepository: Send + Sync {
    /// Returns the union of direct user grants and role grants. Write implies read.
    async fn effective_access(
        &self,
        tenant_id: TenantId,
        user_id: crate::UserId,
        role: crate::Role,
    ) -> Result<Vec<WarehouseAccess>, crate::DomainError>;

    async fn upsert_grant(&self, grant: &WarehouseGrant) -> Result<(), crate::DomainError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarehouseGrant {
    pub id: WarehouseScopeId,
    pub tenant_id: TenantId,
    pub subject_type: WarehouseSubjectType,
    pub subject_id: String,
    pub warehouse_id: WarehouseId,
    pub can_read: bool,
    pub can_write: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarehouseSubjectType {
    User,
    Role,
}

impl WarehouseSubjectType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Role => "role",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub id: UnitId,
    pub tenant_id: TenantId,
    pub code: Option<String>,
    pub name: String,
    pub active: bool,
}

#[async_trait]
pub trait UnitRepository: Send + Sync {
    async fn create(&self, unit: &Unit) -> Result<(), crate::DomainError>;
    async fn find(
        &self,
        tenant_id: TenantId,
        id: UnitId,
    ) -> Result<Option<Unit>, crate::DomainError>;
    async fn list(&self, tenant_id: TenantId) -> Result<Vec<Unit>, crate::DomainError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalMapping {
    pub id: ExternalMappingId,
    pub tenant_id: TenantId,
    pub entity_type: String,
    pub source_system: String,
    pub source_code: String,
    pub target_id: uuid::Uuid,
    pub match_type: String,
    pub confidence_raw: i32,
    pub batch_id: Option<uuid::Uuid>,
}
