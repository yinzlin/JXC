use async_trait::async_trait;
use chrono::{DateTime, Utc};
use jxc_domain::TenantId;

use crate::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountingPeriodStatus {
    Open,
    Closed,
}

impl AccountingPeriodStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AccountingPeriod {
    pub period: String,
    pub status: AccountingPeriodStatus,
    pub closed_at: Option<DateTime<Utc>>,
    pub closed_by: Option<jxc_domain::UserId>,
    pub changed: bool,
}

#[derive(Debug, Clone)]
pub struct ChangeAccountingPeriod {
    pub period: String,
    pub actor_id: jxc_domain::UserId,
    pub reason: Option<String>,
}

#[async_trait]
pub trait AccountingPeriodRepository: Send + Sync {
    /// Lists persisted period rows. Months without a row are implicitly open.
    async fn list(
        &self,
        tenant_id: TenantId,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Vec<AccountingPeriod>, AppError>;

    async fn close(
        &self,
        tenant_id: TenantId,
        command: ChangeAccountingPeriod,
    ) -> Result<AccountingPeriod, AppError>;

    async fn reopen(
        &self,
        tenant_id: TenantId,
        command: ChangeAccountingPeriod,
    ) -> Result<AccountingPeriod, AppError>;
}
