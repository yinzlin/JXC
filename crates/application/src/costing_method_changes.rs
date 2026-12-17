use std::sync::Arc;

use chrono::{NaiveDate, Utc};
use jxc_contracts::{
    CostingMethodChangeDto, DecideCostingMethodChange, RequestCostingMethodChange,
};
use jxc_domain::{
    AuditLogId, AuditLogRepository, CostingMethod, CostingMethodChange, CostingMethodChangeId,
    CostingMethodChangeKind, CostingMethodChangeRepository, CostingMethodChangeStatus,
    GoodsRepository, Page, SkuId, TenantId, UserId,
};

use crate::{
    AccountingPeriodRepository, AccountingPeriodStatus, ActorContext, AppError, require_admin,
};

pub struct CostingMethodChangeService {
    changes: Arc<dyn CostingMethodChangeRepository>,
    periods: Arc<dyn AccountingPeriodRepository>,
    audit_logs: Arc<dyn AuditLogRepository>,
    skus: Arc<dyn GoodsRepository>,
}

impl CostingMethodChangeService {
    pub fn new(
        changes: Arc<dyn CostingMethodChangeRepository>,
        periods: Arc<dyn AccountingPeriodRepository>,
        audit_logs: Arc<dyn AuditLogRepository>,
        skus: Arc<dyn GoodsRepository>,
    ) -> Self {
        Self {
            changes,
            periods,
            audit_logs,
            skus,
        }
    }

    /// 提交变更申请。租户级 sku_id 为空；SKU 级覆盖须属于本租户。
    /// 生效日期不得早于今天；同粒度同时最多一条 pending。
    pub async fn request(
        &self,
        actor: ActorContext,
        request: RequestCostingMethodChange,
    ) -> Result<CostingMethodChangeDto, AppError> {
        require_admin(actor.role)?;
        let kind = CostingMethodChangeKind::parse(&request.change_kind)
            .ok_or_else(|| AppError::validation("变更类型无效"))?;
        let effective_date = parse_effective_date(&request.effective_date)?;
        if effective_date < Utc::now().date_naive() {
            return Err(AppError::validation("生效日期不能早于今天"));
        }

        let sku_id = match request.sku_id.as_deref() {
            Some(raw) if !raw.trim().is_empty() => {
                let id: SkuId = raw
                    .trim()
                    .parse()
                    .map_err(|_| AppError::validation("SKU ID 无效"))?;
                if self.skus.find_sku(actor.tenant_id, id).await?.is_none() {
                    return Err(AppError::not_found("SKU 不存在"));
                }
                Some(id)
            }
            _ => None,
        };

        if self.changes.has_pending(actor.tenant_id, sku_id).await? {
            return Err(AppError::conflict("该范围已有待审批的变更申请"));
        }

        let now = Utc::now();
        let change = match kind {
            CostingMethodChangeKind::Request => {
                let method_text = request
                    .target_method
                    .as_deref()
                    .ok_or_else(|| AppError::validation("设置变更必须提供目标方法"))?;
                let target_method = CostingMethod::parse_setting(method_text)
                    .ok_or_else(|| AppError::validation("目标成本核算方式无效"))?;
                CostingMethodChange::request(
                    actor.tenant_id,
                    actor.user_id,
                    target_method,
                    sku_id,
                    effective_date,
                    request.reason,
                    now,
                )?
            }
            CostingMethodChangeKind::Cancel => {
                let sku = sku_id.ok_or_else(|| AppError::validation("取消覆盖必须指定 SKU"))?;
                if !self
                    .changes
                    .has_effective_sku_override(actor.tenant_id, sku, effective_date)
                    .await?
                {
                    return Err(AppError::conflict("该 SKU 在生效日期没有可取消的覆盖"));
                }
                CostingMethodChange::cancel(
                    actor.tenant_id,
                    actor.user_id,
                    sku,
                    effective_date,
                    request.reason,
                    now,
                )?
            }
        };
        self.changes.create(&change).await?;
        Ok(to_dto(&change))
    }

    pub async fn get(
        &self,
        actor: ActorContext,
        id: CostingMethodChangeId,
    ) -> Result<CostingMethodChangeDto, AppError> {
        self.changes
            .get(actor.tenant_id, id)
            .await?
            .map(|change| to_dto(&change))
            .ok_or_else(|| AppError::not_found("变更申请不存在"))
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        sku_id: Option<SkuId>,
        status: Option<CostingMethodChangeStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<CostingMethodChangeDto>, AppError> {
        let page = self
            .changes
            .list(
                actor.tenant_id,
                sku_id,
                status,
                limit.clamp(1, 200),
                offset.max(0),
            )
            .await?;
        Ok(Page {
            items: page.items.iter().map(to_dto).collect(),
            total: page.total,
        })
    }

    /// 审批或驳回。批准前校验生效日期未落入已结账期间；CAS 保证并发下
    /// 只有一次裁决成功。批准后写审计，账本按生效日期与 SKU 自动择法。
    pub async fn decide(
        &self,
        actor: ActorContext,
        id: CostingMethodChangeId,
        request: DecideCostingMethodChange,
    ) -> Result<CostingMethodChangeDto, AppError> {
        require_admin(actor.role)?;
        let Some(existing) = self.changes.get(actor.tenant_id, id).await? else {
            return Err(AppError::not_found("变更申请不存在"));
        };
        if request.approve {
            self.reject_if_closed(actor.tenant_id, existing.effective_date)
                .await?;
        }
        let now = Utc::now();
        let decision = existing.decide(request.approve, actor.user_id, request.reason, now)?;
        if self.changes.decide(actor.tenant_id, &decision).await? == 0 {
            return Err(AppError::conflict("该变更申请已被裁决，请刷新后重试"));
        }
        self.append_audit(actor.tenant_id, actor.user_id, &decision)
            .await?;
        Ok(to_dto(&decision))
    }

    async fn reject_if_closed(
        &self,
        tenant_id: TenantId,
        effective_date: NaiveDate,
    ) -> Result<(), AppError> {
        let period = effective_date.format("%Y-%m").to_string();
        let rows = self
            .periods
            .list(tenant_id, Some(&period), Some(&period))
            .await?;
        if rows
            .iter()
            .any(|row| row.status == AccountingPeriodStatus::Closed)
        {
            return Err(AppError::conflict(format!(
                "会计期间 {period} 已结账，不能在已结账期间生效成本方法变更，请先反结账"
            )));
        }
        Ok(())
    }

    async fn append_audit(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        change: &CostingMethodChange,
    ) -> Result<(), AppError> {
        let action = if change.status == CostingMethodChangeStatus::Approved {
            "costing_method_change.approve"
        } else {
            "costing_method_change.reject"
        };
        let detail = serde_json::json!({
            "change_id": change.id.to_string(),
            "change_kind": change.change_kind.as_str(),
            "sku_id": change.sku_id.map(|id| id.to_string()),
            "target_method": change.target_method.map(|m| m.as_setting_str()),
            "effective_date": change.effective_date.to_string(),
            "status": change.status.as_str(),
            "decision_reason": change.decision_reason,
        });
        self.audit_logs
            .append(
                AuditLogId::new(),
                Some(tenant_id),
                Some(user_id),
                action,
                "costing_method_change",
                Some(&change.id.to_string()),
                detail,
            )
            .await?;
        Ok(())
    }

    /// 账本按单据日期与 SKU 查询生效方法；无已批准变更时回退基线设置。
    pub async fn effective_method(
        &self,
        tenant_id: TenantId,
        sku_id: Option<SkuId>,
        on_date: NaiveDate,
    ) -> Result<Option<CostingMethod>, AppError> {
        Ok(self
            .changes
            .effective_method_on(tenant_id, sku_id, on_date)
            .await?)
    }
}

fn parse_effective_date(value: &str) -> Result<NaiveDate, AppError> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d")
        .map_err(|_| AppError::validation("生效日期必须为 YYYY-MM-DD 格式"))
}

fn to_dto(change: &CostingMethodChange) -> CostingMethodChangeDto {
    CostingMethodChangeDto {
        id: change.id.to_string(),
        change_kind: change.change_kind.as_str().to_string(),
        sku_id: change.sku_id.map(|id| id.to_string()),
        target_method: change.target_method.map(|m| m.as_setting_str().to_string()),
        effective_date: change.effective_date.format("%Y-%m-%d").to_string(),
        status: change.status.as_str().to_string(),
        reason: change.reason.clone(),
        requested_by: change.requested_by.to_string(),
        requested_at: change.requested_at.to_rfc3339(),
        decided_by: change.decided_by.map(|id| id.to_string()),
        decided_at: change.decided_at.map(|at| at.to_rfc3339()),
        decision_reason: change.decision_reason.clone(),
        created_at: change.created_at.to_rfc3339(),
    }
}
