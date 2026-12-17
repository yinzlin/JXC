use std::sync::Arc;

use chrono::{NaiveDate, Utc};
use jxc_contracts::{
    CostingMethodChangeDto, DecideCostingMethodChange, RequestCostingMethodChange,
};
use jxc_domain::{
    AuditLogId, AuditLogRepository, CostingMethod, CostingMethodChange, CostingMethodChangeId,
    CostingMethodChangeRepository, CostingMethodChangeStatus, Page, TenantId, UserId,
};

use crate::{
    AccountingPeriodRepository, AccountingPeriodStatus, ActorContext, AppError, require_admin,
};

pub struct CostingMethodChangeService {
    changes: Arc<dyn CostingMethodChangeRepository>,
    periods: Arc<dyn AccountingPeriodRepository>,
    audit_logs: Arc<dyn AuditLogRepository>,
}

impl CostingMethodChangeService {
    pub fn new(
        changes: Arc<dyn CostingMethodChangeRepository>,
        periods: Arc<dyn AccountingPeriodRepository>,
        audit_logs: Arc<dyn AuditLogRepository>,
    ) -> Self {
        Self {
            changes,
            periods,
            audit_logs,
        }
    }

    /// 提交变更申请。生效日期不得早于今天，避免为已发生业务追溯切换口径。
    pub async fn request(
        &self,
        actor: ActorContext,
        request: RequestCostingMethodChange,
    ) -> Result<CostingMethodChangeDto, AppError> {
        require_admin(actor.role)?;
        let target_method = CostingMethod::parse_setting(&request.target_method)
            .ok_or_else(|| AppError::validation("目标成本核算方式无效"))?;
        let effective_date = parse_effective_date(&request.effective_date)?;
        if effective_date < Utc::now().date_naive() {
            return Err(AppError::validation("生效日期不能早于今天"));
        }
        let now = Utc::now();
        let change = CostingMethodChange::request(
            actor.tenant_id,
            actor.user_id,
            target_method,
            effective_date,
            request.reason,
            now,
        )?;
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
        status: Option<CostingMethodChangeStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<CostingMethodChangeDto>, AppError> {
        let page = self
            .changes
            .list(actor.tenant_id, status, limit.clamp(1, 200), offset.max(0))
            .await?;
        Ok(Page {
            items: page.items.iter().map(to_dto).collect(),
            total: page.total,
        })
    }

    /// 审批或驳回。批准前再次校验生效日期未落入已结账期间；CAS 写入保证
    /// 并发下只有一次裁决成功。批准后写审计，账本按生效日期自动择法，
    /// 不改写历史成本流水。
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
            "target_method": change.target_method.as_setting_str(),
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

    /// 账本按单据日期查询生效方法；无已批准变更时由调用方回退基线设置。
    pub async fn effective_method(
        &self,
        tenant_id: TenantId,
        on_date: NaiveDate,
    ) -> Result<Option<CostingMethod>, AppError> {
        Ok(self.changes.effective_method_on(tenant_id, on_date).await?)
    }
}

fn parse_effective_date(value: &str) -> Result<NaiveDate, AppError> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d")
        .map_err(|_| AppError::validation("生效日期必须为 YYYY-MM-DD 格式"))
}

fn to_dto(change: &CostingMethodChange) -> CostingMethodChangeDto {
    CostingMethodChangeDto {
        id: change.id.to_string(),
        target_method: change.target_method.as_setting_str().to_string(),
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
