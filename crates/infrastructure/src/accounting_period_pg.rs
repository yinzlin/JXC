#![cfg(feature = "postgres")]

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};

use jxc_application::{
    AccountingPeriod, AccountingPeriodRepository, AccountingPeriodStatus, AppError,
    ChangeAccountingPeriod,
};
use jxc_domain::{AccountingPeriodId, AuditLogId, TenantId, UserId};

use crate::error::InfraError;

pub struct PgAccountingPeriodRepository {
    pool: PgPool,
}

impl PgAccountingPeriodRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Debug, FromRow)]
struct PeriodRow {
    period: String,
    status: String,
    closed_at: Option<DateTime<Utc>>,
    closed_by: Option<uuid::Uuid>,
}

#[async_trait]
impl AccountingPeriodRepository for PgAccountingPeriodRepository {
    async fn list(
        &self,
        tenant_id: TenantId,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Vec<AccountingPeriod>, AppError> {
        let rows = sqlx::query_as::<_, PeriodRow>(
            "SELECT period,status,closed_at,closed_by FROM accounting_periods \
             WHERE tenant_id=$1 AND ($2::text IS NULL OR period>=$2) \
               AND ($3::text IS NULL OR period<=$3) ORDER BY period DESC",
        )
        .bind(tenant_id.as_uuid())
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        lock_period(&mut tx, tenant_id, &command.period).await?;
        let existing = load_for_update(&mut tx, tenant_id, &command.period).await?;
        let now = Utc::now();
        let changed = !matches!(
            existing,
            Some(PeriodRow { status, .. }) if status == "closed"
        );
        if changed {
            sqlx::query(
                "INSERT INTO accounting_periods \
                 (id,tenant_id,period,status,closed_at,closed_by,created_at,updated_at) \
                 VALUES ($1,$2,$3,'closed',$4,$5,$4,$4) \
                 ON CONFLICT (tenant_id,period) DO UPDATE SET \
                   status='closed',closed_at=EXCLUDED.closed_at, \
                   closed_by=EXCLUDED.closed_by,updated_at=EXCLUDED.updated_at",
            )
            .bind(AccountingPeriodId::new().as_uuid())
            .bind(tenant_id.as_uuid())
            .bind(&command.period)
            .bind(now)
            .bind(command.actor_id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        lock_period(&mut tx, tenant_id, &command.period).await?;
        let existing = load_for_update(&mut tx, tenant_id, &command.period).await?;
        let now = Utc::now();
        let changed = matches!(
            existing,
            Some(PeriodRow { ref status, .. }) if status == "closed"
        );
        if changed {
            sqlx::query(
                "UPDATE accounting_periods SET status='open',closed_at=NULL, \
                 closed_by=NULL,updated_at=$3 WHERE tenant_id=$1 AND period=$2",
            )
            .bind(tenant_id.as_uuid())
            .bind(&command.period)
            .bind(now)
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

pub(crate) async fn lock_period(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    period: &str,
) -> Result<(), AppError> {
    lock_period_mode(tx, tenant_id, period, false).await
}

pub(crate) async fn lock_period_for_check(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    period: &str,
) -> Result<(), AppError> {
    lock_period_mode(tx, tenant_id, period, true).await
}

async fn lock_period_mode(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    period: &str,
    shared: bool,
) -> Result<(), AppError> {
    // Row locks do not serialize insertion when the period row does not yet
    // exist. A transaction-scoped advisory lock covers both insert and update.
    // Posting takes the shared lock; close/reopen takes the exclusive lock.
    let key = format!("{tenant_id}:{period}");
    let sql = if shared {
        "SELECT pg_advisory_xact_lock_shared(hashtext($1))"
    } else {
        "SELECT pg_advisory_xact_lock(hashtext($1))"
    };
    sqlx::query(sql)
        .bind(key)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
    Ok(())
}

async fn load_for_update(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    period: &str,
) -> Result<Option<PeriodRow>, AppError> {
    let row = sqlx::query_as::<_, PeriodRow>(
        "SELECT period,status,closed_at,closed_by FROM accounting_periods \
         WHERE tenant_id=$1 AND period=$2 FOR UPDATE",
    )
    .bind(tenant_id.as_uuid())
    .bind(period)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(row)
}

async fn load_required(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    period: &str,
) -> Result<PeriodRow, AppError> {
    load_for_update(tx, tenant_id, period)
        .await?
        .ok_or_else(|| AppError::infrastructure("结账后期间记录不存在"))
}

async fn insert_audit(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    command: &ChangeAccountingPeriod,
    action: &str,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    let audit_id = AuditLogId::new();
    let detail = serde_json::json!({
        "period": command.period,
        "reason": command.reason,
    });
    sqlx::query(
        "INSERT INTO accounting_period_audits \
         (id,tenant_id,period,action,reason,actor_id,created_at) \
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(audit_id.as_uuid())
    .bind(tenant_id.as_uuid())
    .bind(&command.period)
    .bind(action)
    .bind(&command.reason)
    .bind(command.actor_id.as_uuid())
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    sqlx::query(
        "INSERT INTO audit_logs \
         (id,tenant_id,user_id,action,object_type,object_id,detail,created_at) \
         VALUES ($1,$2,$3,$4,'accounting_period',$5,$6,$7)",
    )
    .bind(audit_id.as_uuid())
    .bind(tenant_id.as_uuid())
    .bind(command.actor_id.as_uuid())
    .bind(format!("accounting_period.{action}"))
    .bind(&command.period)
    .bind(detail)
    .bind(now)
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
    Ok(AccountingPeriod {
        period: row.period,
        status,
        closed_at: row.closed_at,
        closed_by: row.closed_by.map(UserId::from_uuid),
        changed: false,
    })
}
