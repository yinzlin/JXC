use async_trait::async_trait;

use crate::{
    CostingMethod, CostingMethodChange, CostingMethodChangeId, CostingMethodChangeStatus,
    ExternalMappingId, Goods, GoodsId, ImportBatch, ImportBatchId, ImportBatchStatus,
    ImportDocumentReservation, ImportMatchCandidate, ImportRowStatus, ImportSourceDocumentStatus,
    ImportStagingRow, MasterDataAuditLog, MasterDataAuditTargetType, MonthEndBatchBalance,
    MonthEndClosing, MonthEndClosingId, MonthEndClosingStatus, MonthlyAverageInput, Page, Product,
    ProductId, Sku, SkuId, SkuUnit, TenantId, UnitId, UserId, WarehouseId, WarehouseScopeId,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldProductGoodsSummary {
    pub product_id: ProductId,
    pub goods_id: GoodsId,
    pub name: String,
    pub spec_base: Option<String>,
    pub category_id: Option<crate::CategoryId>,
    pub base_unit_id: Option<UnitId>,
    pub base_unit_name: String,
    pub active: bool,
}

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
    async fn create_goods_idempotent(
        &self,
        goods: &Goods,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<Goods>, crate::DomainError>;
    async fn update_goods(&self, goods: &Goods) -> Result<(), crate::DomainError>;
    async fn update_goods_idempotent(
        &self,
        goods: &Goods,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<Goods>, crate::DomainError>;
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
    async fn list_goods(&self, tenant_id: TenantId) -> Result<Vec<Goods>, crate::DomainError>;
    async fn search_goods(
        &self,
        tenant_id: TenantId,
        keyword: &str,
        active: Option<bool>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<Goods>, i64), crate::DomainError>;
    async fn create_goods_with_default_sku(
        &self,
        goods: &Goods,
        sku: &Sku,
    ) -> Result<(), crate::DomainError>;
    async fn create_goods_with_default_sku_idempotent(
        &self,
        goods: &Goods,
        sku: &Sku,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<(Goods, Sku)>, crate::DomainError>;
    async fn deactivation_impact(
        &self,
        tenant_id: TenantId,
        target: DeactivationTarget,
    ) -> Result<DeactivationImpact, crate::DomainError>;
    async fn goods_merge_impact(
        &self,
        tenant_id: TenantId,
        source: GoodsId,
        target: GoodsId,
    ) -> Result<GoodsMergeImpact, crate::DomainError>;
    async fn merge_goods(
        &self,
        tenant_id: TenantId,
        source: GoodsId,
        target: GoodsId,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<GoodsMergeResult>, crate::DomainError>;
    /// 删除前预检查：返回所有阻断项计数及是否允许物理删除。
    async fn delete_impact(
        &self,
        tenant_id: TenantId,
        goods_id: GoodsId,
    ) -> Result<GoodsDeleteImpact, crate::DomainError>;
    /// 执行 goods 删除：
    /// - Physical 模式：零业务引用时硬删除 goods + skus，级联清 sku_units/sku_barcodes，置空可空 FK。
    /// - Business 模式：停用 goods + 停用 skus + 置空可空 FK，保留历史单据可追溯。
    /// 两种模式均写 goods/sku 删除审计。旧商品绑定需要先解绑定或删除旧商品。
    async fn delete_goods(
        &self,
        tenant_id: TenantId,
        goods_id: GoodsId,
        mode: GoodsDeleteMode,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<(Goods, Vec<Sku>)>, crate::DomainError>;
    async fn scan_sku(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<SkuScanLookup, crate::DomainError>;

    async fn create_sku(&self, sku: &Sku) -> Result<(), crate::DomainError>;
    async fn create_sku_idempotent(
        &self,
        sku: &Sku,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<Sku>, crate::DomainError>;
    async fn update_sku(&self, sku: &Sku) -> Result<(), crate::DomainError>;
    async fn update_sku_idempotent(
        &self,
        sku: &Sku,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<Sku>, crate::DomainError>;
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
    async fn find_binding_for_sku(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
    ) -> Result<Option<ProductSkuBinding>, crate::DomainError>;
    async fn find_binding_for_product(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Option<ProductSkuBinding>, crate::DomainError>;
    /// 解除单个旧商品与 SKU/goods 的桥接，并清空该商品自有别名、条码、往来关系、
    /// PLU 和价格策略上的共享关联；不影响其他旧商品或 goods/SKU 本体。
    async fn detach_product_from_goods(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<(), crate::DomainError>;
    /// 旧商品列表按当前页 ID 批量读取绑定物料展示字段，避免加载全量主数据或逐行查询。
    async fn find_goods_specs_for_products(
        &self,
        tenant_id: TenantId,
        product_ids: &[ProductId],
    ) -> Result<Vec<OldProductGoodsSummary>, crate::DomainError>;
    /// 为新建 SKU 建立旧资料兼容载体；已有绑定直接返回，不按编码猜测或合并旧商品。
    async fn ensure_legacy_product_for_sku(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<ProductSkuBinding, crate::DomainError>;
    /// 为旧商品事务化生成默认物料、rate=1 SKU 和基础单位并建立绑定。
    /// 已存在绑定时直接返回原绑定；编码与现有物料/SKU 冲突时不得隐式合并。
    async fn ensure_default_product_sku(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
        created_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<ProductSkuBinding, crate::DomainError>;
    /// 新版旧商品新增：同一事务建立物料、默认 SKU、旧商品、基础单位与绑定。
    /// 重放同一幂等键按记录 ID 返回同一旧商品；编码冲突时不猜测、不合并已有物料。
    async fn create_legacy_product_with_default_sku(
        &self,
        product: &Product,
        goods: &Goods,
        sku: &Sku,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<Product, crate::DomainError>;

    async fn list_master_data_audit_logs(
        &self,
        tenant_id: TenantId,
        target_type: Option<MasterDataAuditTargetType>,
        target_id: Option<uuid::Uuid>,
        actor_user_id: Option<UserId>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<MasterDataAuditLog>, i64), crate::DomainError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdempotentGoodsWrite<T> {
    pub value: T,
    pub replayed: bool,
    pub response_json: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SkuScanLookup {
    pub matches: Vec<SkuScanMatch>,
    pub unbound_products: Vec<(ProductId, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkuScanMatch {
    pub sku: Sku,
    pub goods: Goods,
    pub matched_by: Vec<String>,
    pub product_id: Option<ProductId>,
    pub product_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoodsMergeImpact {
    pub source: Goods,
    pub target: Goods,
    pub source_sku_count: i64,
    pub active_sku_count: i64,
    pub stock_row_count: i64,
    pub stock_warehouse_count: i64,
    pub external_mapping_count: i64,
    pub external_mapping_conflict_count: i64,
    pub external_mapping_conflicts: Vec<String>,
    pub deactivation: DeactivationImpact,
    pub base_unit_compatible: bool,
}

impl GoodsMergeImpact {
    pub fn blockers(&self) -> Vec<String> {
        let mut blockers = Vec::new();
        if self.source.id == self.target.id {
            blockers.push("源物料和目标物料不能相同".to_string());
        }
        if self.source.merged_to_goods_id.is_some() {
            blockers.push("源物料已合并，不能重复合并".to_string());
        }
        if !self.target.active || self.target.merged_to_goods_id.is_some() {
            blockers.push("目标物料必须处于启用且未合并状态".to_string());
        }
        if !self.base_unit_compatible {
            blockers
                .push("源物料与目标物料的基准单位不一致，不能合并；请先统一基准单位".to_string());
        }
        if self.deactivation.blocked() {
            blockers.push(self.deactivation.message());
        }
        if self.external_mapping_conflict_count > 0 {
            blockers.push(format!(
                "有 {} 个外部来源编码在源/目标物料间冲突，请先解绑或改绑",
                self.external_mapping_conflict_count
            ));
        }
        blockers
    }

    pub fn allowed(&self) -> bool {
        self.blockers().is_empty()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoodsMergeResult {
    pub source: Goods,
    pub target: Goods,
    pub moved_sku_count: i64,
    pub moved_external_mapping_count: i64,
}

/// Goods 删除阻断信息：物理删除只允许在零业务引用时执行；否则走业务级删除。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GoodsDeleteImpact {
    pub stock_qty_rows: i64,
    pub active_reservation_rows: i64,
    pub stock_bill_detail_rows: i64,
    pub legacy_order_line_rows: i64,
    pub expiry_alert_rows: i64,
    pub bound_legacy_products: Vec<ProductId>,
    pub bound_legacy_product_count: i64,
    pub sku_count: i64,
    pub sku_with_non_null_fk_count: i64,
    /// 指向该物料且因 rename 审计不可变而无法置空的别名行数。
    pub immutable_rename_alias_rows: i64,
    /// 已合并到该物料的源物料数；删除目标会使源物料的合并指针悬空。
    pub merged_source_goods_rows: i64,
}

impl GoodsDeleteImpact {
    /// 是否可以物理删除（无任何业务引用）。
    pub fn allows_physical_delete(&self) -> bool {
        self.stock_qty_rows == 0
            && self.active_reservation_rows == 0
            && self.stock_bill_detail_rows == 0
            && self.legacy_order_line_rows == 0
            && self.expiry_alert_rows == 0
            && self.sku_with_non_null_fk_count == 0
            && self.immutable_rename_alias_rows == 0
            && self.merged_source_goods_rows == 0
    }

    /// 业务级删除阻断：仅当有未审核单据时阻断；有历史业务引用但均为已完成/关闭/作废单据时允许业务级删除。
    /// 注：业务级删除 = goods.active=false + skus.active=false + 置空可空 FK + 审计，保留历史单据可追溯。
    pub fn blockers(&self) -> Vec<String> {
        let mut blockers = Vec::new();
        if self.bound_legacy_product_count > 0 {
            blockers.push(format!(
                "有 {} 个旧商品绑定到该物料；请先取消绑定或删除旧商品",
                self.bound_legacy_product_count
            ));
        }
        blockers
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoodsDeleteMode {
    /// 物理删除：零业务引用时的硬删除；级联删除 sku_units/sku_barcodes，置空可空 FK。
    Physical,
    /// 业务级删除：停用 goods + 停用 skus + 置空可空 FK；保留历史单据可追溯。
    Business,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeactivationTarget {
    Goods(GoodsId),
    Sku(SkuId),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeactivationImpact {
    pub open_stock_bills: Vec<String>,
    pub open_legacy_orders: Vec<String>,
    pub bound_product_ids: Vec<ProductId>,
    pub open_stock_bill_count: i64,
    pub open_legacy_order_count: i64,
}

impl DeactivationImpact {
    pub fn blocked(&self) -> bool {
        self.open_stock_bill_count > 0 || self.open_legacy_order_count > 0
    }

    pub fn message(&self) -> String {
        let mut parts = Vec::new();
        if self.open_stock_bill_count > 0 {
            let suffix = if self.open_stock_bill_count > self.open_stock_bills.len() as i64 {
                "等"
            } else {
                ""
            };
            parts.push(format!(
                "未审核库存单据（共 {} 张）：{}{suffix}",
                self.open_stock_bill_count,
                self.open_stock_bills.join("、")
            ));
        }
        if self.open_legacy_order_count > 0 {
            let suffix = if self.open_legacy_order_count > self.open_legacy_orders.len() as i64 {
                "等"
            } else {
                ""
            };
            parts.push(format!(
                "未审核旧订单（共 {} 张）：{}{suffix}",
                self.open_legacy_order_count,
                self.open_legacy_orders.join("、")
            ));
        }
        if parts.is_empty() {
            "没有阻止停用的未审核单据".to_string()
        } else {
            format!(
                "存在未审核单据，不能停用；请先审核、关闭或作废。{}",
                parts.join("；")
            )
        }
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExternalEntityType {
    Goods,
    Sku,
    Partner,
    Warehouse,
}

impl ExternalEntityType {
    pub const ALL: [Self; 4] = [Self::Goods, Self::Sku, Self::Partner, Self::Warehouse];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Goods => "goods",
            Self::Sku => "sku",
            Self::Partner => "partner",
            Self::Warehouse => "warehouse",
        }
    }

    pub fn parse(value: &str) -> Result<Self, crate::DomainError> {
        match value.trim().to_ascii_lowercase().as_str() {
            "goods" => Ok(Self::Goods),
            "sku" => Ok(Self::Sku),
            "partner" => Ok(Self::Partner),
            "warehouse" => Ok(Self::Warehouse),
            _ => Err(crate::DomainError::validation(
                "实体类型仅支持 goods、sku、partner、warehouse",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingMatchType {
    Strong,
    Scored,
    Manual,
}

impl MappingMatchType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strong => "strong",
            Self::Scored => "scored",
            Self::Manual => "manual",
        }
    }

    pub fn parse(value: &str) -> Result<Self, crate::DomainError> {
        match value.trim().to_ascii_lowercase().as_str() {
            "strong" => Ok(Self::Strong),
            "scored" => Ok(Self::Scored),
            "manual" => Ok(Self::Manual),
            _ => Err(crate::DomainError::validation(
                "匹配方式仅支持 strong、scored、manual",
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalMapping {
    pub id: ExternalMappingId,
    pub tenant_id: TenantId,
    pub entity_type: ExternalEntityType,
    pub source_system: String,
    pub source_code: String,
    pub target_id: uuid::Uuid,
    pub match_type: MappingMatchType,
    /// 万分之一为单位，10000 表示 100%。
    pub confidence_raw: i32,
    pub batch_id: Option<uuid::Uuid>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

impl ExternalMapping {
    pub fn new(
        tenant_id: TenantId,
        entity_type: ExternalEntityType,
        source_system: impl Into<String>,
        source_code: impl Into<String>,
        target_id: uuid::Uuid,
        match_type: MappingMatchType,
        confidence_raw: i32,
    ) -> Result<Self, crate::DomainError> {
        let (source_system, source_code) = Self::normalize_source(source_system, source_code)?;
        if !(0..=10_000).contains(&confidence_raw) {
            return Err(crate::DomainError::validation(
                "映射置信度必须在 0 到 1 之间",
            ));
        }
        Ok(Self {
            id: ExternalMappingId::new(),
            tenant_id,
            entity_type,
            source_system,
            source_code,
            target_id,
            match_type,
            confidence_raw,
            batch_id: None,
            created_at: chrono::Utc::now(),
        })
    }

    pub fn normalize_source(
        source_system: impl Into<String>,
        source_code: impl Into<String>,
    ) -> Result<(String, String), crate::DomainError> {
        let source_system = source_system.into().trim().to_string();
        let source_code = source_code.into().trim().to_string();
        if source_system.is_empty() || source_system.chars().count() > 64 {
            return Err(crate::DomainError::validation(
                "来源系统长度必须为 1-64 个字符",
            ));
        }
        if source_code.is_empty() || source_code.chars().count() > 128 {
            return Err(crate::DomainError::validation(
                "来源编码长度必须为 1-128 个字符",
            ));
        }
        Ok((source_system, source_code))
    }

    /// 用于幂等作用域和数据库锁；长度前缀避免分隔符碰撞。
    pub fn source_reference(&self) -> String {
        format!(
            "{}:{}:{}:{}:{}",
            self.entity_type.as_str(),
            self.source_system.chars().count(),
            self.source_system,
            self.source_code.chars().count(),
            self.source_code
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExternalMappingFilter {
    pub entity_type: Option<ExternalEntityType>,
    pub source_system: Option<String>,
    pub target_id: Option<uuid::Uuid>,
    pub limit: i64,
    pub offset: i64,
}

#[async_trait]
pub trait ExternalMappingRepository: Send + Sync {
    async fn find_by_source(
        &self,
        tenant_id: TenantId,
        entity_type: ExternalEntityType,
        source_system: &str,
        source_code: &str,
    ) -> Result<Option<ExternalMapping>, crate::DomainError>;

    async fn get(
        &self,
        tenant_id: TenantId,
        id: ExternalMappingId,
    ) -> Result<Option<ExternalMapping>, crate::DomainError>;

    async fn list(
        &self,
        tenant_id: TenantId,
        filter: ExternalMappingFilter,
    ) -> Result<Page<ExternalMapping>, crate::DomainError>;

    async fn bind(
        &self,
        mapping: &ExternalMapping,
        idempotency_key: &str,
    ) -> Result<ExternalMapping, crate::DomainError>;

    async fn unbind(
        &self,
        tenant_id: TenantId,
        id: ExternalMappingId,
        idempotency_key: &str,
    ) -> Result<(), crate::DomainError>;
}

/// 计价方法变更申请仓储。裁决用状态 CAS 防止并发重复审批；账本在事务内
/// 按单据日期与 SKU 查询已批准变更决定计价方法。
#[async_trait]
pub trait CostingMethodChangeRepository: Send + Sync {
    async fn create(&self, change: &CostingMethodChange) -> Result<(), crate::DomainError>;

    async fn get(
        &self,
        tenant_id: TenantId,
        id: CostingMethodChangeId,
    ) -> Result<Option<CostingMethodChange>, crate::DomainError>;

    async fn list(
        &self,
        tenant_id: TenantId,
        sku_id: Option<SkuId>,
        status: Option<CostingMethodChangeStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<CostingMethodChange>, crate::DomainError>;

    /// 仅当记录仍为 pending 时写入裁决结果，返回受影响行数用于冲突判定。
    async fn decide(
        &self,
        tenant_id: TenantId,
        decision: &CostingMethodChange,
    ) -> Result<u64, crate::DomainError>;

    /// 某粒度（sku_id=None 租户级 / Some 为 SKU 级）在 on_date 是否已有
    /// pending 申请，用于同粒度唯一约束的应用层前置校验。
    async fn has_pending(
        &self,
        tenant_id: TenantId,
        sku_id: Option<SkuId>,
    ) -> Result<bool, crate::DomainError>;

    /// 取某 SKU 在 on_date 生效的覆盖方法：SKU 级最近已批准变更（request
    /// 返回目标方法，cancel 返回 None 表示回退），再退租户级最近已批准
    /// request。sku_id=None 时仅查租户级。
    async fn effective_method_on(
        &self,
        tenant_id: TenantId,
        sku_id: Option<SkuId>,
        on_date: chrono::NaiveDate,
    ) -> Result<Option<CostingMethod>, crate::DomainError>;

    /// 该 SKU 在 on_date 是否已有生效的覆盖（用于 cancel 前置校验）。
    async fn has_effective_sku_override(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
        on_date: chrono::NaiveDate,
    ) -> Result<bool, crate::DomainError>;
}

/// 月结单仓储。`active` 只返回非 `reopened` 的当前单；状态变更用 CAS，
/// 保证复核/锁定/反结账不会被并发重复执行。
#[async_trait]
pub trait MonthEndClosingRepository: Send + Sync {
    async fn create(&self, closing: &MonthEndClosing) -> Result<(), crate::DomainError>;

    async fn get(
        &self,
        tenant_id: TenantId,
        id: MonthEndClosingId,
    ) -> Result<Option<MonthEndClosing>, crate::DomainError>;

    async fn active(
        &self,
        tenant_id: TenantId,
        period: &str,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
    ) -> Result<Option<MonthEndClosing>, crate::DomainError>;

    async fn list(
        &self,
        tenant_id: TenantId,
        period: Option<&str>,
        warehouse_id: Option<WarehouseId>,
        sku_id: Option<SkuId>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<MonthEndClosing>, crate::DomainError>;

    /// 仅当状态仍为 `from` 时写入 `to`，返回受影响行数。
    #[allow(clippy::too_many_arguments)]
    async fn transition(
        &self,
        tenant_id: TenantId,
        id: MonthEndClosingId,
        from: MonthEndClosingStatus,
        to: MonthEndClosingStatus,
        actor_id: UserId,
        reason: Option<&str>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<u64, crate::DomainError>;

    /// 原子地把已锁定月结单改为 `reopened`，并冲销该单生成的调整流水。
    /// 返回受影响月结单行数；并发重复反结账返回 0。
    async fn reopen(
        &self,
        tenant_id: TenantId,
        id: MonthEndClosingId,
        actor_id: UserId,
        reason: &str,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<u64, crate::DomainError>;

    /// 读取指定期间/仓库/SKU 的期初、入库、调整与暂估出库流水。
    async fn load_calculation_input(
        &self,
        tenant_id: TenantId,
        period: &str,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
    ) -> Result<MonthlyAverageInput, crate::DomainError>;

    /// 月末仍结存的批次余额，用于锁定月结时按批次调整到月末加权单价。
    async fn load_batch_balances(
        &self,
        tenant_id: TenantId,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
    ) -> Result<Vec<MonthEndBatchBalance>, crate::DomainError>;

    /// 反结账时把该月结单生成的调整流水标记为已冲销。
    async fn mark_adjustments_reversed(
        &self,
        tenant_id: TenantId,
        closing_id: MonthEndClosingId,
    ) -> Result<u64, crate::DomainError>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportBatchFilter {
    pub status: Option<ImportBatchStatus>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportCandidateQuery {
    pub entity_type: ExternalEntityType,
    pub name: String,
    pub spec: String,
    pub unit_name: String,
    pub category_hint: Option<String>,
    pub limit: i64,
}

/// 导入批次仓储。所有写操作按租户和批次键隔离；来源单据用数据库唯一键
/// `(tenant_id, source_system, source_doc_no)` 幂等，已记账行不允许覆盖。
#[async_trait]
pub trait ImportRepository: Send + Sync {
    async fn create_batch(&self, batch: &ImportBatch) -> Result<(), crate::DomainError>;

    async fn get_batch(
        &self,
        tenant_id: TenantId,
        id: ImportBatchId,
    ) -> Result<Option<ImportBatch>, crate::DomainError>;

    async fn list_batches(
        &self,
        tenant_id: TenantId,
        filter: ImportBatchFilter,
    ) -> Result<Page<ImportBatch>, crate::DomainError>;

    async fn update_batch(&self, batch: &ImportBatch) -> Result<(), crate::DomainError>;

    async fn append_rows(&self, rows: &[ImportStagingRow]) -> Result<(), crate::DomainError>;

    async fn list_rows(
        &self,
        tenant_id: TenantId,
        batch_id: ImportBatchId,
        status: Option<ImportRowStatus>,
    ) -> Result<Vec<ImportStagingRow>, crate::DomainError>;

    async fn update_row(&self, row: &ImportStagingRow) -> Result<(), crate::DomainError>;

    /// 按 `source_system + source_doc_no` 占位；重复推送返回 Replayed，
    /// 已记账来源返回 ImportedConflict，禁止覆盖。
    async fn reserve_source_document(
        &self,
        tenant_id: TenantId,
        batch_id: ImportBatchId,
        source_system: &str,
        source_doc_no: &str,
    ) -> Result<ImportDocumentReservation, crate::DomainError>;

    async fn source_document_status(
        &self,
        tenant_id: TenantId,
        source_system: &str,
        source_doc_no: &str,
    ) -> Result<Option<ImportSourceDocumentStatus>, crate::DomainError>;

    async fn find_candidates(
        &self,
        tenant_id: TenantId,
        query: &ImportCandidateQuery,
    ) -> Result<Vec<ImportMatchCandidate>, crate::DomainError>;

    async fn unit_factor(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
        unit_name: &str,
    ) -> Result<Option<crate::Rate6>, crate::DomainError>;

    async fn validate_target(
        &self,
        tenant_id: TenantId,
        entity_type: ExternalEntityType,
        target_id: uuid::Uuid,
    ) -> Result<bool, crate::DomainError>;

    /// 仅回滚未记账批次：删除暂存/映射/来源占位，并把批次置为 rolled_back。
    async fn rollback(
        &self,
        tenant_id: TenantId,
        batch_id: ImportBatchId,
        status: ImportSourceDocumentStatus,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<u64, crate::DomainError>;
}

/// Task 14 价格表仓储：新价格表/明细与遗留价格策略共同参与取价解析。
#[async_trait]
pub trait PriceListRepository: Send + Sync {
    async fn create_list(&self, list: &crate::PriceList) -> Result<(), crate::DomainError>;
    async fn update_list(&self, list: &crate::PriceList) -> Result<(), crate::DomainError>;
    async fn delete_list(
        &self,
        tenant_id: TenantId,
        id: crate::PriceListId,
    ) -> Result<(), crate::DomainError>;
    async fn find_list(
        &self,
        tenant_id: TenantId,
        id: crate::PriceListId,
    ) -> Result<Option<crate::PriceList>, crate::DomainError>;
    async fn find_list_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<crate::PriceList>, crate::DomainError>;
    async fn list_lists(
        &self,
        tenant_id: TenantId,
        kind: Option<crate::PriceListKind>,
        active: Option<bool>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<crate::PriceList>, crate::DomainError>;

    async fn add_item(&self, item: &crate::PriceListItem) -> Result<(), crate::DomainError>;
    async fn delete_item(
        &self,
        tenant_id: TenantId,
        id: crate::PriceListItemId,
    ) -> Result<(), crate::DomainError>;
    async fn list_items(
        &self,
        tenant_id: TenantId,
        list_id: crate::PriceListId,
    ) -> Result<Vec<crate::PriceListItem>, crate::DomainError>;

    async fn resolve_candidates(
        &self,
        query: &crate::PriceListQuery,
    ) -> Result<Vec<crate::PriceCandidate>, crate::DomainError>;

    async fn save_order_price_snapshot(
        &self,
        snapshot: &crate::OrderPriceSnapshot,
    ) -> Result<(), crate::DomainError>;
    async fn order_price_snapshots(
        &self,
        tenant_id: TenantId,
        order_type: crate::PriceListKind,
        order_id: uuid::Uuid,
    ) -> Result<Vec<crate::OrderPriceSnapshot>, crate::DomainError>;
}

/// Task 14 BOM：父子件均引用 goods，版本在租户+父件内唯一，默认版本唯一。
#[async_trait]
pub trait BomRepository: Send + Sync {
    async fn create(&self, bom: &crate::Bom) -> Result<(), crate::DomainError>;
    async fn update(&self, bom: &crate::Bom) -> Result<(), crate::DomainError>;
    async fn delete(&self, tenant_id: TenantId, id: crate::BomId)
    -> Result<(), crate::DomainError>;
    async fn find(
        &self,
        tenant_id: TenantId,
        id: crate::BomId,
    ) -> Result<Option<crate::Bom>, crate::DomainError>;
    async fn find_version(
        &self,
        tenant_id: TenantId,
        goods_id: crate::GoodsId,
        version: &str,
    ) -> Result<Option<crate::Bom>, crate::DomainError>;
    async fn list(
        &self,
        tenant_id: TenantId,
        goods_id: Option<crate::GoodsId>,
        enabled: Option<bool>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<crate::Bom>, crate::DomainError>;
    async fn clear_default(
        &self,
        tenant_id: TenantId,
        goods_id: crate::GoodsId,
        except_id: Option<crate::BomId>,
    ) -> Result<(), crate::DomainError>;

    async fn add_item(&self, item: &crate::BomItem) -> Result<(), crate::DomainError>;
    async fn delete_item(
        &self,
        tenant_id: TenantId,
        id: crate::BomItemId,
    ) -> Result<(), crate::DomainError>;
    async fn list_items(
        &self,
        tenant_id: TenantId,
        bom_id: crate::BomId,
    ) -> Result<Vec<crate::BomItem>, crate::DomainError>;
}

/// Task 14 序列号：租户内唯一，出入库状态一致，并绑定个别计价成本层。
#[async_trait]
pub trait SerialNumberRepository: Send + Sync {
    async fn create_many(&self, serials: &[crate::SerialNumber]) -> Result<(), crate::DomainError>;
    async fn find(
        &self,
        tenant_id: TenantId,
        id: crate::SerialNumberId,
    ) -> Result<Option<crate::SerialNumber>, crate::DomainError>;
    async fn find_by_no(
        &self,
        tenant_id: TenantId,
        serial_no: &str,
    ) -> Result<Option<crate::SerialNumber>, crate::DomainError>;
    async fn list(
        &self,
        tenant_id: TenantId,
        sku_id: Option<crate::SkuId>,
        warehouse_id: Option<crate::WarehouseId>,
        status: Option<crate::SerialNumberStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<crate::SerialNumber>, crate::DomainError>;
    async fn update(&self, serial: &crate::SerialNumber) -> Result<(), crate::DomainError>;
}

/// Task 14 自定义属性：租户内定义强类型/版本/生效期，值受定义约束。
#[async_trait]
pub trait AttributeRepository: Send + Sync {
    async fn create_definition(
        &self,
        definition: &crate::AttributeDefinition,
    ) -> Result<(), crate::DomainError>;
    async fn update_definition(
        &self,
        definition: &crate::AttributeDefinition,
    ) -> Result<(), crate::DomainError>;
    async fn find_definition(
        &self,
        tenant_id: TenantId,
        id: crate::AttributeDefinitionId,
    ) -> Result<Option<crate::AttributeDefinition>, crate::DomainError>;
    async fn find_definition_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
        version: &str,
    ) -> Result<Option<crate::AttributeDefinition>, crate::DomainError>;
    async fn list_definitions(
        &self,
        tenant_id: TenantId,
        status: Option<crate::AttributeDefinitionStatus>,
        industry_code: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<crate::AttributeDefinition>, crate::DomainError>;
    async fn deactivate_other_versions(
        &self,
        tenant_id: TenantId,
        code: &str,
        except_id: crate::AttributeDefinitionId,
    ) -> Result<(), crate::DomainError>;

    async fn upsert_value(
        &self,
        value: &crate::GoodsAttributeValue,
    ) -> Result<(), crate::DomainError>;
    async fn find_value(
        &self,
        tenant_id: TenantId,
        goods_id: crate::GoodsId,
        definition_id: crate::AttributeDefinitionId,
    ) -> Result<Option<crate::GoodsAttributeValue>, crate::DomainError>;
    async fn list_values(
        &self,
        tenant_id: TenantId,
        goods_id: crate::GoodsId,
    ) -> Result<Vec<(crate::AttributeDefinition, crate::GoodsAttributeValue)>, crate::DomainError>;
}
