use std::{collections::BTreeSet, sync::Arc};

use jxc_contracts::{ExpiringStockV2Dto, StockBalanceV2Dto, StockFlowV2Dto};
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
}
