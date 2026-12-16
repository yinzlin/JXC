use async_trait::async_trait;
use jxc_application::{
    AccountingPeriodRepository, AccountingPeriodService, AccountingPeriodStatus, AppError,
    ChangeAccountingPeriod,
};
use jxc_domain::{Role, TenantId, UserId};

#[derive(Default)]
struct MemoryPeriods;

#[async_trait]
impl AccountingPeriodRepository for MemoryPeriods {
    async fn list(
        &self,
        _tenant_id: TenantId,
        _from: Option<&str>,
        _to: Option<&str>,
    ) -> Result<Vec<jxc_application::AccountingPeriod>, AppError> {
        Ok(vec![])
    }

    async fn close(
        &self,
        _tenant_id: TenantId,
        command: ChangeAccountingPeriod,
    ) -> Result<jxc_application::AccountingPeriod, AppError> {
        Ok(jxc_application::AccountingPeriod {
            period: command.period,
            status: AccountingPeriodStatus::Closed,
            closed_at: None,
            closed_by: Some(command.actor_id),
            changed: true,
        })
    }

    async fn reopen(
        &self,
        _tenant_id: TenantId,
        command: ChangeAccountingPeriod,
    ) -> Result<jxc_application::AccountingPeriod, AppError> {
        Ok(jxc_application::AccountingPeriod {
            period: command.period,
            status: AccountingPeriodStatus::Open,
            closed_at: None,
            closed_by: None,
            changed: true,
        })
    }
}

fn actor(role: Role) -> jxc_application::ActorContext {
    jxc_application::ActorContext {
        user_id: UserId::new(),
        tenant_id: TenantId::new(),
        role,
    }
}

#[tokio::test]
async fn only_admin_can_change_periods_and_reopen_requires_reason() {
    let service = AccountingPeriodService::new(std::sync::Arc::new(MemoryPeriods));

    let error = service
        .close(
            actor(Role::Warehouse),
            "2026-12".into(),
            jxc_contracts::ChangeAccountingPeriodRequest { reason: None },
        )
        .await
        .unwrap_err();
    assert!(matches!(error, AppError::Forbidden));

    let error = service
        .reopen(
            actor(Role::Admin),
            "2026-12".into(),
            jxc_contracts::ChangeAccountingPeriodRequest { reason: None },
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("反结账必须填写原因"), "{error}");

    service
        .close(
            actor(Role::Admin),
            "2026-12".into(),
            jxc_contracts::ChangeAccountingPeriodRequest {
                reason: Some("月结".into()),
            },
        )
        .await
        .unwrap();
    service
        .reopen(
            actor(Role::Admin),
            "2026-12".into(),
            jxc_contracts::ChangeAccountingPeriodRequest {
                reason: Some("补录单据".into()),
            },
        )
        .await
        .unwrap();

    let error = service
        .close(
            actor(Role::Admin),
            "2026-13".into(),
            jxc_contracts::ChangeAccountingPeriodRequest { reason: None },
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("YYYY-MM"), "{error}");

    // Period status is readable by non-admin operators.
    service
        .list(
            actor(Role::Sales),
            jxc_contracts::AccountingPeriodListQuery::default(),
        )
        .await
        .unwrap();
}
