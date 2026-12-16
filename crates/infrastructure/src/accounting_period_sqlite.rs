#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use chrono::Utc;
use sqlx::SqlitePool;

use jxc_application::{
    AccountingPeriod, AccountingPeriodRepository, AccountingPeriodStatus, AppError,
    ChangeAccountingPeriod,
};
use jxc_domain::{TenantId, UserId};

use crate::{error::InfraError, sqlite::support};

pub struct SqliteAccountingPeriodRepository {
    pool: SqlitePool,
}

impl SqliteAccountingPeriodRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[derive(sqlx::FromRow)]
struct PeriodRow {
    period: String,
    status: String,
    closed_at: Option<String>,
    closed_by: Option<String>,
}

#[async_trait]
impl AccountingPeriodRepository for SqliteAccountingPeriodRepository {
    async fn list(
        &self,
        tenant_id: TenantId,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Vec<AccountingPeriod>, AppError> {
        let rows = sqlx::query_as::<_, PeriodRow>(
            "SELECT period,status,closed_at,closed_by FROM accounting_periods \
             WHERE tenant_id=?1 AND (?2 IS NULL OR period>=?2) \
               AND (?3 IS NULL OR period<=?3) ORDER BY period DESC",
        )
        .bind(tenant_id.to_string())
        .bind(from)
        .bind(to)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.into_iter().map(map_row).collect()
    }

    async fn close(
        &self,
        tenant_id: TenantId,
        command: ChangeAccountingPeriod,
    ) -> Result<AccountingPeriod, AppError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let existing = load_for_update(&mut tx, tenant_id, &command.period).await?;
        let now = chrono::Utc::now();
        let changed = match &existing {
            Some(row) if row.status == "closed" => false,
            _ => {
                sqlx::query(
                    "INSERT INTO accounting_periods \
                     (id,tenant_id,period,status,closed_at,closed_by,created_at,updated_at) \
                     VALUES (?1,?2,?3,'closed',?4,?5,?4,?4) \
                     ON CONFLICT (tenant_id,period) DO UPDATE SET \
                       status='closed',closed_at=excluded.closed_at, \
                       closed_by=excluded.closed_by,updated_at=excluded.updated_at",
                )
                .bind(jxc_domain::AccountingPeriodId::new().to_string())
                .bind(tenant_id.to_string())
                .bind(&command.period)
                .bind(support::timestamp(now))
                .bind(command.actor_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(InfraError::from)?;
                true
            }
        };
        if changed {
            insert_audit(&mut tx, tenant_id, &command, "close", now).await?;
        }
        let row = load_required(&mut tx, tenant_id, &command.period).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(AccountingPeriod {
            changed,
            ..map_row(row)?
        })
    }

    async fn reopen(
        &self,
        tenant_id: TenantId,
        command: ChangeAccountingPeriod,
    ) -> Result<AccountingPeriod, AppError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let existing = load_for_update(&mut tx, tenant_id, &command.period).await?;
        let now = chrono::Utc::now();
        let changed = existing.as_ref().is_some_and(|row| row.status == "closed");
        if changed {
            sqlx::query(
                "UPDATE accounting_periods SET status='open',closed_at=NULL, \
                 closed_by=NULL,updated_at=?3 WHERE tenant_id=?1 AND period=?2",
            )
            .bind(tenant_id.to_string())
            .bind(&command.period)
            .bind(support::timestamp(now))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            insert_audit(&mut tx, tenant_id, &command, "reopen", now).await?;
        }
        let row = match existing {
            Some(_) => load_required(&mut tx, tenant_id, &command.period).await?,
            None => PeriodRow {
                period: command.period.clone(),
                status: "open".into(),
                closed_at: None,
                closed_by: None,
            },
        };
        tx.commit().await.map_err(InfraError::from)?;
        Ok(AccountingPeriod {
            changed,
            ..map_row(row)?
        })
    }
}

async fn load_for_update(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    period: &str,
) -> Result<Option<PeriodRow>, AppError> {
    // BEGIN IMMEDIATE serializes writers; the select remains explicit so the
    // same code shape can be mirrored by PostgreSQL's FOR UPDATE.
    let row = sqlx::query_as::<_, PeriodRow>(
        "SELECT period,status,closed_at,closed_by FROM accounting_periods \
         WHERE tenant_id=?1 AND period=?2",
    )
    .bind(tenant_id.to_string())
    .bind(period)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(row)
}

async fn load_required(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    period: &str,
) -> Result<PeriodRow, AppError> {
    load_for_update(tx, tenant_id, period)
        .await?
        .ok_or_else(|| AppError::infrastructure("结账后期间记录不存在"))
}

async fn insert_audit(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    command: &ChangeAccountingPeriod,
    action: &str,
    now: chrono::DateTime<Utc>,
) -> Result<(), AppError> {
    let audit_id = jxc_domain::AuditLogId::new();
    let detail = serde_json::json!({
        "period": command.period,
        "reason": command.reason,
    });
    sqlx::query(
        "INSERT INTO accounting_period_audits \
         (id,tenant_id,period,action,reason,actor_id,created_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
    )
    .bind(audit_id.to_string())
    .bind(tenant_id.to_string())
    .bind(&command.period)
    .bind(action)
    .bind(&command.reason)
    .bind(command.actor_id.to_string())
    .bind(support::timestamp(now))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    // Mirror the same action into the unified audit trail in the same
    // transaction, so a successful period change can never lose its audit.
    sqlx::query(
        "INSERT INTO audit_logs \
         (id,tenant_id,user_id,action,object_type,object_id,detail,created_at) \
         VALUES (?1,?2,?3,?4,'accounting_period',?5,?6,?7)",
    )
    .bind(audit_id.to_string())
    .bind(tenant_id.to_string())
    .bind(command.actor_id.to_string())
    .bind(format!("accounting_period.{action}"))
    .bind(&command.period)
    .bind(serde_json::to_string(&detail).map_err(InfraError::message)?)
    .bind(support::timestamp(now))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

fn map_row(row: PeriodRow) -> Result<AccountingPeriod, AppError> {
    let status = match row.status.as_str() {
        "open" => AccountingPeriodStatus::Open,
        "closed" => AccountingPeriodStatus::Closed,
        other => return Err(AppError::infrastructure(format!("未知期间状态 {other}"))),
    };
    let closed_by = row
        .closed_by
        .as_deref()
        .map(|value| {
            value
                .parse::<uuid::Uuid>()
                .map(UserId::from_uuid)
                .map_err(|_| AppError::infrastructure("无效的 closed_by 用户 ID"))
        })
        .transpose()?;
    let closed_at = row
        .closed_at
        .as_deref()
        .map(support::parse_datetime)
        .transpose()
        .map_err(|error| AppError::infrastructure(error.to_string()))?;
    Ok(AccountingPeriod {
        period: row.period,
        status,
        closed_at,
        closed_by,
        changed: false,
    })
}
