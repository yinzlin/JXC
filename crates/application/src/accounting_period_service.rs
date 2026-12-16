use std::sync::Arc;

use jxc_contracts::{
    AccountingPeriodDto, AccountingPeriodListQuery, AccountingPeriodListResponse,
    ChangeAccountingPeriodRequest,
};

use crate::{AccountingPeriod, AccountingPeriodRepository, ActorContext, AppError};

pub struct AccountingPeriodService {
    repository: Arc<dyn AccountingPeriodRepository>,
}

impl AccountingPeriodService {
    pub fn new(repository: Arc<dyn AccountingPeriodRepository>) -> Self {
        Self { repository }
    }

    fn require_admin(actor: &ActorContext) -> Result<(), AppError> {
        if actor.role == jxc_domain::Role::Admin {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        query: AccountingPeriodListQuery,
    ) -> Result<AccountingPeriodListResponse, AppError> {
        // Status is useful to every operator; only close/reopen is restricted
        // to administrators (TR-10.3).
        let from = query.from.as_deref().map(valid_period).transpose()?;
        let to = query.to.as_deref().map(valid_period).transpose()?;
        if let (Some(from), Some(to)) = (from, to)
            && from > to
        {
            return Err(AppError::validation("起始期间不能晚于结束期间"));
        }
        let items = self
            .repository
            .list(actor.tenant_id, from, to)
            .await?
            .into_iter()
            .map(period_dto)
            .collect();
        Ok(AccountingPeriodListResponse { items })
    }

    pub async fn get(
        &self,
        actor: ActorContext,
        period: String,
    ) -> Result<AccountingPeriodDto, AppError> {
        let period = valid_period(&period)?.to_string();
        let existing = self
            .repository
            .list(actor.tenant_id, Some(&period), Some(&period))
            .await?
            .into_iter()
            .next()
            .unwrap_or(AccountingPeriod {
                period,
                status: crate::AccountingPeriodStatus::Open,
                closed_at: None,
                closed_by: None,
                changed: false,
            });
        Ok(period_dto(existing))
    }

    pub async fn close(
        &self,
        actor: ActorContext,
        period: String,
        request: ChangeAccountingPeriodRequest,
    ) -> Result<AccountingPeriodDto, AppError> {
        Self::require_admin(&actor)?;
        let period = valid_period(&period)?.to_string();
        let reason = normalized_reason(request.reason)?;
        let result = self
            .repository
            .close(
                actor.tenant_id,
                crate::ChangeAccountingPeriod {
                    period,
                    actor_id: actor.user_id,
                    reason,
                },
            )
            .await?;
        Ok(period_dto(result))
    }

    pub async fn reopen(
        &self,
        actor: ActorContext,
        period: String,
        request: ChangeAccountingPeriodRequest,
    ) -> Result<AccountingPeriodDto, AppError> {
        Self::require_admin(&actor)?;
        let period = valid_period(&period)?.to_string();
        // TR-10.3: reopening always requires a reason, including repeated
        // requests for an already-open period, so attempts are explainable.
        let reason = normalized_reason(request.reason)?
            .filter(|value| !value.is_empty())
            .ok_or_else(|| AppError::validation("反结账必须填写原因"))?;
        let result = self
            .repository
            .reopen(
                actor.tenant_id,
                crate::ChangeAccountingPeriod {
                    period,
                    actor_id: actor.user_id,
                    reason: Some(reason),
                },
            )
            .await?;
        Ok(period_dto(result))
    }
}

fn valid_period(value: &str) -> Result<&str, AppError> {
    let value = value.trim();
    let invalid = || AppError::validation("会计期间格式必须为 YYYY-MM");
    if value.len() != 7 {
        return Err(invalid());
    }
    let month = value
        .get(5..7)
        .and_then(|part| part.parse::<u32>().ok())
        .unwrap_or(0);
    let valid = value.as_bytes()[..4].iter().all(u8::is_ascii_digit)
        && value.as_bytes()[4] == b'-'
        && value.as_bytes()[5..].iter().all(u8::is_ascii_digit)
        && (1..=12).contains(&month);
    if valid { Ok(value) } else { Err(invalid()) }
}

fn normalized_reason(reason: Option<String>) -> Result<Option<String>, AppError> {
    match reason {
        Some(value) if value.trim().is_empty() => Err(AppError::validation("审计原因不能为空白")),
        Some(value) if value.chars().count() > 500 => {
            Err(AppError::validation("审计原因不能超过 500 个字符"))
        }
        Some(value) => Ok(Some(value.trim().to_string())),
        None => Ok(None),
    }
}

fn period_dto(period: AccountingPeriod) -> AccountingPeriodDto {
    AccountingPeriodDto {
        period: period.period,
        status: period.status.as_str().to_string(),
        closed_at: period.closed_at,
        closed_by: period.closed_by.map(jxc_domain::UserId::as_uuid),
    }
}
