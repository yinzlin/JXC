use std::{collections::BTreeSet, sync::Arc};

use jxc_contracts::{
    CostLayerDto, ExpiredReleaseAuditDto, ExpiringStockV2Dto, StockBalanceV2Dto, StockFlowV2Dto,
    StockReconciliationReportDto,
};
use jxc_domain::*;

use crate::{ActorContext, AppError};

#[async_trait::async_trait]
pub trait StockLedgerQueryRepository: Send + Sync {
    async fn list_balances(
        &self,
        tenant_id: TenantId,
        warehouse_ids: Option<&BTreeSet<WarehouseId>>,
        sku_id: Option<SkuId>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<StockBalanceV2Dto>, AppError>;

    async fn list_flows(
        &self,
        tenant_id: TenantId,
        warehouse_ids: Option<&BTreeSet<WarehouseId>>,
        sku_id: Option<SkuId>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<StockFlowV2Dto>, AppError>;

    /// Open costing layers for one warehouse/SKU, restricted to readable
    /// warehouses. Layer balances exclude reversed issues.
    async fn list_cost_layers(
        &self,
        tenant_id: TenantId,
        warehouse_ids: Option<&BTreeSet<WarehouseId>>,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
        limit: i64,
    ) -> Result<Vec<CostLayerDto>, AppError>;

    /// Batches expiring within `days` (including already-expired ones),
    /// restricted to the readable warehouse set at SQL level.
    async fn list_expiring(
        &self,
        tenant_id: TenantId,
        warehouse_ids: Option<&BTreeSet<WarehouseId>>,
        days: i64,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<ExpiringStockV2Dto>, AppError>;

    /// Authorized expiry-release audit events whose referenced bill is
    /// readable in all of its source/target/transit warehouses.
    async fn list_expired_release_audits(
        &self,
        tenant_id: TenantId,
        warehouse_ids: &BTreeSet<WarehouseId>,
        warehouse_id: Option<WarehouseId>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<ExpiredReleaseAuditDto>, AppError>;

    /// Read-only quantity/cost/flow reconciliation for readable warehouses.
    async fn reconcile_stocks(
        &self,
        tenant_id: TenantId,
        warehouse_ids: &BTreeSet<WarehouseId>,
        warehouse_id: Option<WarehouseId>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<StockReconciliationReportDto, AppError>;
}

pub struct StockQueryService {
    repository: Arc<dyn StockLedgerQueryRepository>,
    scopes: Arc<dyn WarehouseScopeRepository>,
}

impl StockQueryService {
    pub fn new(
        repository: Arc<dyn StockLedgerQueryRepository>,
        scopes: Arc<dyn WarehouseScopeRepository>,
    ) -> Self {
        Self { repository, scopes }
    }

    async fn scope(&self, actor: &ActorContext) -> Result<Option<BTreeSet<WarehouseId>>, AppError> {
        let access = self
            .scopes
            .effective_access(actor.tenant_id, actor.user_id, actor.role)
            .await?;
        Ok(Some(
            access
                .into_iter()
                .filter(|item| item.effective_read())
                .map(|item| item.warehouse_id)
                .collect(),
        ))
    }

    pub async fn balances(
        &self,
        actor: ActorContext,
        sku_id: Option<SkuId>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<StockBalanceV2Dto>, AppError> {
        let scope = self.scope(&actor).await?;
        if scope.as_ref().is_some_and(|ids| ids.is_empty()) {
            return Ok(Vec::new());
        }
        self.repository
            .list_balances(
                actor.tenant_id,
                scope.as_ref(),
                sku_id,
                limit.clamp(1, 200),
                offset.max(0),
            )
            .await
    }

    pub async fn flows(
        &self,
        actor: ActorContext,
        sku_id: Option<SkuId>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<StockFlowV2Dto>, AppError> {
        let scope = self.scope(&actor).await?;
        if scope.as_ref().is_some_and(|ids| ids.is_empty()) {
            return Ok(Vec::new());
        }
        self.repository
            .list_flows(
                actor.tenant_id,
                scope.as_ref(),
                sku_id,
                limit.clamp(1, 200),
                offset.max(0),
            )
            .await
    }

    pub async fn cost_layers(
        &self,
        actor: ActorContext,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
    ) -> Result<Vec<CostLayerDto>, AppError> {
        let scope = self.scope(&actor).await?.unwrap_or_default();
        if !scope.contains(&warehouse_id) {
            return Err(AppError::Forbidden);
        }
        self.repository
            .list_cost_layers(actor.tenant_id, Some(&scope), warehouse_id, sku_id, 200)
            .await
    }

    pub async fn expiring(
        &self,
        actor: ActorContext,
        days: i64,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<ExpiringStockV2Dto>, AppError> {
        let scope = self.scope(&actor).await?;
        if scope.as_ref().is_some_and(|ids| ids.is_empty()) {
            return Ok(Vec::new());
        }
        self.repository
            .list_expiring(
                actor.tenant_id,
                scope.as_ref(),
                days.clamp(1, 3650),
                limit.clamp(1, 200),
                offset.max(0),
            )
            .await
    }

    pub async fn expired_release_audits(
        &self,
        actor: ActorContext,
        warehouse_id: Option<WarehouseId>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<ExpiredReleaseAuditDto>, AppError> {
        let scope = self.scope(&actor).await?.unwrap_or_default();
        if let Some(warehouse_id) = warehouse_id
            && !scope.contains(&warehouse_id)
        {
            return Err(AppError::Forbidden);
        }
        let limit = limit.clamp(1, 200);
        let offset = offset.max(0);
        if scope.is_empty() {
            return Ok(Page {
                items: Vec::new(),
                total: 0,
            });
        }
        self.repository
            .list_expired_release_audits(actor.tenant_id, &scope, warehouse_id, limit, offset)
            .await
    }

    pub async fn reconcile(
        &self,
        actor: ActorContext,
        warehouse_id: Option<WarehouseId>,
    ) -> Result<StockReconciliationReportDto, AppError> {
        let scope = self.scope(&actor).await?.unwrap_or_default();
        if let Some(warehouse_id) = warehouse_id
            && !scope.contains(&warehouse_id)
        {
            return Err(AppError::Forbidden);
        }
        if scope.is_empty() {
            return Ok(StockReconciliationReportDto {
                balanced: true,
                stocks_scanned: 0,
                flows_scanned: 0,
                cost_flows_scanned: 0,
                issues_total: 0,
                quantity_issues: 0,
                cost_issues: 0,
                flow_balance_issues: 0,
                orphan_flow_issues: 0,
                issues: Vec::new(),
                truncated: false,
                scanned_at: chrono::Utc::now(),
            });
        }
        self.repository
            .reconcile_stocks(actor.tenant_id, &scope, warehouse_id, chrono::Utc::now())
            .await
    }
}
