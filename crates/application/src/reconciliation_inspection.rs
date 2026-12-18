use std::{collections::BTreeSet, sync::Arc};

use jxc_contracts::{
    Page, ReconciliationAlertDto, ReconciliationAlertQuery, ReconciliationRunDto,
    ReconciliationRunQuery, StockReconciliationReportDto,
};
use jxc_domain::{TenantId, WarehouseId};

use crate::{ActorContext, AppError, StockLedgerQueryRepository, require_admin};

/// 巡检记录的持久化端口。与只读对账仓储分离：巡检落库是系统级写操作，
/// 仅由后台调度或管理员 CLI 触发，不经过普通业务请求。
#[async_trait::async_trait]
pub trait ReconciliationInspectionRepository: Send + Sync {
    /// 列出全部租户 ID（仅供后台巡检遍历，不面向 HTTP）。
    async fn list_tenant_ids(&self) -> Result<Vec<TenantId>, AppError>;

    /// 列出租户内全部仓库（巡检覆盖全仓，不做用户授权过滤）。
    async fn list_all_warehouse_ids(
        &self,
        tenant_id: TenantId,
    ) -> Result<BTreeSet<WarehouseId>, AppError>;

    /// 保存一次巡检摘要及其全部差异告警（同事务）。
    async fn save_run(
        &self,
        tenant_id: TenantId,
        report: &StockReconciliationReportDto,
    ) -> Result<ReconciliationRunDto, AppError>;

    async fn list_runs(
        &self,
        tenant_id: Option<TenantId>,
        query: &ReconciliationRunQuery,
    ) -> Result<Page<ReconciliationRunDto>, AppError>;

    async fn list_alerts(
        &self,
        tenant_id: Option<TenantId>,
        query: &ReconciliationAlertQuery,
    ) -> Result<Page<ReconciliationAlertDto>, AppError>;

    async fn resolve_alert(
        &self,
        tenant_id: TenantId,
        alert_id: jxc_domain::ReconciliationAlertId,
        reason: &str,
    ) -> Result<ReconciliationAlertDto, AppError>;
}

/// 日检对账巡检：对指定租户全仓执行只读对账，把摘要与差异落库，
/// 供后台告警与人工处理。巡检只读库存账本，绝不修改库存或流水。
pub struct ReconciliationInspectionService {
    inspection: Arc<dyn ReconciliationInspectionRepository>,
    ledger_query: Arc<dyn StockLedgerQueryRepository>,
}

impl ReconciliationInspectionService {
    pub fn new(
        inspection: Arc<dyn ReconciliationInspectionRepository>,
        ledger_query: Arc<dyn StockLedgerQueryRepository>,
    ) -> Self {
        Self {
            inspection,
            ledger_query,
        }
    }

    /// 对单个租户执行全仓巡检并落库。返回落库后的巡检摘要。
    pub async fn inspect_tenant(
        &self,
        tenant_id: TenantId,
        scanned_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<ReconciliationRunDto, AppError> {
        let warehouses = self.inspection.list_all_warehouse_ids(tenant_id).await?;
        let report = self
            .ledger_query
            .reconcile_stocks(tenant_id, &warehouses, None, scanned_at)
            .await?;
        self.inspection.save_run(tenant_id, &report).await
    }

    /// 遍历全部租户执行巡检，返回每个租户的巡检摘要。
    /// 单个租户失败不阻断其余租户，错误以 Err 收集后由调用方决定如何处理。
    pub async fn inspect_all(
        &self,
        scanned_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<ReconciliationRunDto>, AppError> {
        let tenants = self.inspection.list_tenant_ids().await?;
        let mut runs = Vec::with_capacity(tenants.len());
        for tenant_id in tenants {
            runs.push(self.inspect_tenant(tenant_id, scanned_at).await?);
        }
        Ok(runs)
    }

    /// HTTP 入口：管理员触发当前租户的巡检。
    pub async fn run_current_tenant(
        &self,
        actor: ActorContext,
    ) -> Result<ReconciliationRunDto, AppError> {
        require_admin(actor.role)?;
        self.inspect_tenant(actor.tenant_id, chrono::Utc::now())
            .await
    }

    pub async fn list_runs(
        &self,
        actor: ActorContext,
        query: ReconciliationRunQuery,
    ) -> Result<Page<ReconciliationRunDto>, AppError> {
        require_admin(actor.role)?;
        self.inspection
            .list_runs(Some(actor.tenant_id), &query)
            .await
    }

    pub async fn list_alerts(
        &self,
        actor: ActorContext,
        query: ReconciliationAlertQuery,
    ) -> Result<Page<ReconciliationAlertDto>, AppError> {
        require_admin(actor.role)?;
        self.inspection
            .list_alerts(Some(actor.tenant_id), &query)
            .await
    }

    pub async fn resolve_alert(
        &self,
        actor: ActorContext,
        alert_id: jxc_domain::ReconciliationAlertId,
        reason: &str,
    ) -> Result<ReconciliationAlertDto, AppError> {
        require_admin(actor.role)?;
        if reason.trim().is_empty() || reason.chars().count() > 500 {
            return Err(AppError::validation("处理原因必须为 1–500 个字符"));
        }
        self.inspection
            .resolve_alert(actor.tenant_id, alert_id, reason.trim())
            .await
    }
}
