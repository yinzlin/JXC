use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::{CostingMethod, CostingMethodChangeId, DomainError, SkuId, TenantId, UserId};

/// 计价方法变更类型：设置覆盖（租户级或 SKU 级）/ 取消 SKU 覆盖（恢复继承）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CostingMethodChangeKind {
    Request,
    Cancel,
}

impl CostingMethodChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Cancel => "cancel",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "request" => Some(Self::Request),
            "cancel" => Some(Self::Cancel),
            _ => None,
        }
    }
}

/// 计价方法变更审批状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CostingMethodChangeStatus {
    Pending,
    Approved,
    Rejected,
}

impl CostingMethodChangeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "pending" => Some(Self::Pending),
            "approved" => Some(Self::Approved),
            "rejected" => Some(Self::Rejected),
            _ => None,
        }
    }
}

/// 一次计价方法变更申请。`sku_id=None` 表示租户级基线变更；`sku_id=Some`
/// 表示该 SKU 的覆盖。`change_kind=Cancel` 仅对 SKU 有效，表示从生效日起
/// 取消该 SKU 覆盖、回退继承租户级方法。生效日期决定账本从哪一天起应用，
/// 早于生效日期的单据按旧方法记账，历史成本流水不回溯重算。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CostingMethodChange {
    pub id: CostingMethodChangeId,
    pub tenant_id: TenantId,
    pub change_kind: CostingMethodChangeKind,
    pub sku_id: Option<SkuId>,
    pub target_method: Option<CostingMethod>,
    pub effective_date: chrono::NaiveDate,
    pub status: CostingMethodChangeStatus,
    pub reason: String,
    pub requested_by: UserId,
    pub requested_at: DateTime<Utc>,
    pub decided_by: Option<UserId>,
    pub decided_at: Option<DateTime<Utc>>,
    pub decision_reason: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl CostingMethodChange {
    fn validate_reason(reason: &str) -> Result<String, DomainError> {
        let reason = reason.trim().to_string();
        if reason.is_empty() {
            return Err(DomainError::validation("变更原因不能为空"));
        }
        if reason.chars().count() > 500 {
            return Err(DomainError::validation("变更原因不能超过 500 个字符"));
        }
        Ok(reason)
    }

    /// 申请设置变更。`sku_id=None` 为租户级，`Some` 为该 SKU 覆盖。
    #[allow(clippy::too_many_arguments)]
    pub fn request(
        tenant_id: TenantId,
        requested_by: UserId,
        target_method: CostingMethod,
        sku_id: Option<SkuId>,
        effective_date: NaiveDate,
        reason: String,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        let reason = Self::validate_reason(&reason)?;
        Ok(Self {
            id: CostingMethodChangeId::new(),
            tenant_id,
            change_kind: CostingMethodChangeKind::Request,
            sku_id,
            target_method: Some(target_method),
            effective_date,
            status: CostingMethodChangeStatus::Pending,
            reason,
            requested_by,
            requested_at: now,
            decided_by: None,
            decided_at: None,
            decision_reason: None,
            created_at: now,
        })
    }

    /// 申请取消某 SKU 的覆盖（恢复继承租户级方法）。仅允许 SKU 级。
    pub fn cancel(
        tenant_id: TenantId,
        requested_by: UserId,
        sku_id: SkuId,
        effective_date: NaiveDate,
        reason: String,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        let reason = Self::validate_reason(&reason)?;
        Ok(Self {
            id: CostingMethodChangeId::new(),
            tenant_id,
            change_kind: CostingMethodChangeKind::Cancel,
            sku_id: Some(sku_id),
            target_method: None,
            effective_date,
            status: CostingMethodChangeStatus::Pending,
            reason,
            requested_by,
            requested_at: now,
            decided_by: None,
            decided_at: None,
            decision_reason: None,
            created_at: now,
        })
    }

    /// 只有 pending 的申请可以裁决；approved/rejected 为终态。
    pub fn decide(
        &self,
        approved: bool,
        decided_by: UserId,
        decision_reason: String,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        if self.status != CostingMethodChangeStatus::Pending {
            return Err(DomainError::conflict("该变更申请已裁决，不能重复审批"));
        }
        let decision_reason = decision_reason.trim().to_string();
        if approved && decision_reason.is_empty() {
            return Err(DomainError::validation("批准变更必须填写审批意见"));
        }
        if decision_reason.chars().count() > 500 {
            return Err(DomainError::validation("审批意见不能超过 500 个字符"));
        }
        let mut change = self.clone();
        change.status = if approved {
            CostingMethodChangeStatus::Approved
        } else {
            CostingMethodChangeStatus::Rejected
        };
        change.decided_by = Some(decided_by);
        change.decided_at = Some(now);
        change.decision_reason = Some(decision_reason);
        Ok(change)
    }

    pub fn is_pending(&self) -> bool {
        self.status == CostingMethodChangeStatus::Pending
    }

    pub fn is_sku_scoped(&self) -> bool {
        self.sku_id.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tenant_request(reason: &str) -> CostingMethodChange {
        CostingMethodChange::request(
            TenantId::new(),
            UserId::new(),
            CostingMethod::Fifo,
            None,
            NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(),
            reason.into(),
            Utc::now(),
        )
        .unwrap()
    }

    #[test]
    fn request_requires_reason_and_decide_is_terminal() {
        assert!(
            CostingMethodChange::request(
                TenantId::new(),
                UserId::new(),
                CostingMethod::Fifo,
                None,
                NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(),
                "  ".into(),
                Utc::now(),
            )
            .is_err()
        );

        let change = tenant_request("期初切换为先进先出");
        assert!(change.is_pending());
        assert!(!change.is_sku_scoped());
        assert_eq!(change.change_kind, CostingMethodChangeKind::Request);
        let approved = change
            .decide(true, UserId::new(), "同意".into(), Utc::now())
            .unwrap();
        assert_eq!(approved.status, CostingMethodChangeStatus::Approved);
        assert!(approved.decided_at.is_some());
        assert!(
            approved
                .decide(false, UserId::new(), "撤回".into(), Utc::now())
                .is_err()
        );
    }

    #[test]
    fn approval_requires_reason_and_rejection_allows_blank() {
        let change = tenant_request("切换计价方法");
        assert!(
            change
                .decide(true, UserId::new(), " ".into(), Utc::now())
                .is_err()
        );
        let rejected = change
            .decide(false, UserId::new(), String::new(), Utc::now())
            .unwrap();
        assert_eq!(rejected.status, CostingMethodChangeStatus::Rejected);
    }

    #[test]
    fn sku_cancel_has_no_target_method() {
        let change = CostingMethodChange::cancel(
            TenantId::new(),
            UserId::new(),
            SkuId::new(),
            NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(),
            "取消覆盖".into(),
            Utc::now(),
        )
        .unwrap();
        assert_eq!(change.change_kind, CostingMethodChangeKind::Cancel);
        assert!(change.is_sku_scoped());
        assert!(change.target_method.is_none());
        assert!(
            change
                .decide(true, UserId::new(), "同意".into(), Utc::now())
                .is_ok()
        );
    }
}
