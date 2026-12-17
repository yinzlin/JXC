#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use chrono::NaiveDate;
use sqlx::SqlitePool;

use jxc_domain::*;

use crate::{error::InfraError, sqlite::support};

pub struct SqliteCostingMethodChangeRepository {
    pool: SqlitePool,
}

impl SqliteCostingMethodChangeRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

fn map_change(row: &sqlx::sqlite::SqliteRow) -> Result<CostingMethodChange, InfraError> {
    let method_text = support::text(row, "target_method")?;
    let target_method = CostingMethod::parse_setting(&method_text)
        .ok_or_else(|| InfraError::message(format!("无效计价方法: {method_text}")))?;
    let status_text = support::text(row, "status")?;
    let status = CostingMethodChangeStatus::parse(&status_text)
        .ok_or_else(|| InfraError::message(format!("无效审批状态: {status_text}")))?;
    let effective_date =
        NaiveDate::parse_from_str(&support::text(row, "effective_date")?, "%Y-%m-%d")
            .map_err(|error| InfraError::message(format!("无效生效日期: {error}")))?;
    Ok(CostingMethodChange {
        id: support::uuid(row, "id")?.into(),
        tenant_id: support::uuid(row, "tenant_id")?.into(),
        target_method,
        effective_date,
        status,
        reason: support::text(row, "reason")?,
        requested_by: support::uuid(row, "requested_by")?.into(),
        requested_at: support::datetime(row, "requested_at")?,
        decided_by: support::optional_uuid(row, "decided_by")?.map(Into::into),
        decided_at: support::optional_datetime(row, "decided_at")?,
        decision_reason: support::optional_text(row, "decision_reason")?,
        created_at: support::datetime(row, "created_at")?,
    })
}

#[async_trait]
impl CostingMethodChangeRepository for SqliteCostingMethodChangeRepository {
    async fn create(&self, change: &CostingMethodChange) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO costing_method_changes \
             (id,tenant_id,target_method,effective_date,status,reason,requested_by,requested_at, \
              decided_by,decided_at,decision_reason,created_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        )
        .bind(change.id.as_uuid().to_string())
        .bind(change.tenant_id.as_uuid().to_string())
        .bind(change.target_method.as_setting_str())
        .bind(change.effective_date.format("%Y-%m-%d").to_string())
        .bind(change.status.as_str())
        .bind(&change.reason)
        .bind(change.requested_by.as_uuid().to_string())
        .bind(support::timestamp(change.requested_at))
        .bind(change.decided_by.map(|id| id.as_uuid().to_string()))
        .bind(change.decided_at.map(support::timestamp))
        .bind(&change.decision_reason)
        .bind(support::timestamp(change.created_at))
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn get(
        &self,
        tenant_id: TenantId,
        id: CostingMethodChangeId,
    ) -> Result<Option<CostingMethodChange>, DomainError> {
        let row = sqlx::query("SELECT * FROM costing_method_changes WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.as_uuid().to_string())
            .bind(id.as_uuid().to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(InfraError::from)?;
        row.map(|row| map_change(&row))
            .transpose()
            .map_err(Into::into)
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        status: Option<CostingMethodChangeStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<CostingMethodChange>, DomainError> {
        let where_status = status.map(|value| value.as_str());
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM costing_method_changes WHERE tenant_id=?1 \
             AND (?2 IS NULL OR status=?2)",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(where_status)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let rows = sqlx::query(
            "SELECT * FROM costing_method_changes WHERE tenant_id=?1 \
             AND (?2 IS NULL OR status=?2) \
             ORDER BY created_at DESC, id DESC LIMIT ?3 OFFSET ?4",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(where_status)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(Page {
            items: rows
                .iter()
                .map(map_change)
                .collect::<Result<Vec<_>, _>>()
                .map_err(DomainError::from)?,
            total,
        })
    }

    async fn decide(
        &self,
        tenant_id: TenantId,
        decision: &CostingMethodChange,
    ) -> Result<u64, DomainError> {
        let result = sqlx::query(
            "UPDATE costing_method_changes SET status=?3, decided_by=?4, decided_at=?5, \
             decision_reason=?6 WHERE tenant_id=?1 AND id=?2 AND status='pending'",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(decision.id.as_uuid().to_string())
        .bind(decision.status.as_str())
        .bind(decision.decided_by.map(|id| id.as_uuid().to_string()))
        .bind(decision.decided_at.map(support::timestamp))
        .bind(&decision.decision_reason)
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(result.rows_affected())
    }

    async fn effective_method_on(
        &self,
        tenant_id: TenantId,
        on_date: NaiveDate,
    ) -> Result<Option<CostingMethod>, DomainError> {
        let value: Option<String> = sqlx::query_scalar(
            "SELECT target_method FROM costing_method_changes \
             WHERE tenant_id=?1 AND status='approved' AND effective_date<=?2 \
             ORDER BY effective_date DESC, decided_at DESC, id DESC LIMIT 1",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(on_date.format("%Y-%m-%d").to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(value.as_deref().and_then(CostingMethod::parse_setting))
    }
}
