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
    let kind_text = support::text(row, "change_kind")?;
    let change_kind = CostingMethodChangeKind::parse(&kind_text)
        .ok_or_else(|| InfraError::message(format!("无效变更类型: {kind_text}")))?;
    let target_method = support::optional_text(row, "target_method")?
        .and_then(|value| CostingMethod::parse_setting(&value));
    let status_text = support::text(row, "status")?;
    let status = CostingMethodChangeStatus::parse(&status_text)
        .ok_or_else(|| InfraError::message(format!("无效审批状态: {status_text}")))?;
    let effective_date =
        NaiveDate::parse_from_str(&support::text(row, "effective_date")?, "%Y-%m-%d")
            .map_err(|error| InfraError::message(format!("无效生效日期: {error}")))?;
    Ok(CostingMethodChange {
        id: support::uuid(row, "id")?.into(),
        tenant_id: support::uuid(row, "tenant_id")?.into(),
        change_kind,
        sku_id: support::optional_uuid(row, "sku_id")?.map(Into::into),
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

fn sku_key(sku_id: Option<SkuId>) -> String {
    sku_id
        .map(|id| id.as_uuid().to_string())
        .unwrap_or_else(|| "00000000-0000-7000-8000-000000000000".to_string())
}

#[async_trait]
impl CostingMethodChangeRepository for SqliteCostingMethodChangeRepository {
    async fn create(&self, change: &CostingMethodChange) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO costing_method_changes \
             (id,tenant_id,change_kind,sku_id,target_method,effective_date,status,reason, \
              requested_by,requested_at,decided_by,decided_at,decision_reason,created_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        )
        .bind(change.id.as_uuid().to_string())
        .bind(change.tenant_id.as_uuid().to_string())
        .bind(change.change_kind.as_str())
        .bind(change.sku_id.map(|id| id.as_uuid().to_string()))
        .bind(change.target_method.map(|method| method.as_setting_str()))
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
        sku_id: Option<SkuId>,
        status: Option<CostingMethodChangeStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<CostingMethodChange>, DomainError> {
        let where_status = status.map(|value| value.as_str());
        let where_sku = sku_id.map(|id| id.as_uuid().to_string());
        let sql = "SELECT COUNT(*) FROM costing_method_changes WHERE tenant_id=?1 \
                   AND (?2 IS NULL OR sku_id=?2) \
                   AND (?3 IS NULL OR status=?3)";
        let total: i64 = sqlx::query_scalar(sql)
            .bind(tenant_id.as_uuid().to_string())
            .bind(&where_sku)
            .bind(where_status)
            .fetch_one(&self.pool)
            .await
            .map_err(InfraError::from)?;
        let rows = sqlx::query(
            "SELECT * FROM costing_method_changes WHERE tenant_id=?1 \
             AND (?2 IS NULL OR sku_id=?2) \
             AND (?3 IS NULL OR status=?3) \
             ORDER BY created_at DESC, id DESC LIMIT ?4 OFFSET ?5",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(&where_sku)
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

    async fn has_pending(
        &self,
        tenant_id: TenantId,
        sku_id: Option<SkuId>,
    ) -> Result<bool, DomainError> {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM costing_method_changes \
             WHERE tenant_id=?1 AND COALESCE(sku_id,'00000000-0000-7000-8000-000000000000')=?2 \
             AND status='pending'",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(sku_key(sku_id))
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(count > 0)
    }

    async fn effective_method_on(
        &self,
        tenant_id: TenantId,
        sku_id: Option<SkuId>,
        on_date: NaiveDate,
    ) -> Result<Option<CostingMethod>, DomainError> {
        let date = on_date.format("%Y-%m-%d").to_string();
        // SKU 级：取生效日最近一条已批准变更；request 命中即返回目标方法，
        // cancel 命中则回退租户级。
        if let Some(sku) = sku_id {
            let (kind, method): (Option<String>, Option<String>) =
                sqlx::query_as::<_, (String, Option<String>)>(
                    "SELECT change_kind,target_method FROM costing_method_changes \
                     WHERE tenant_id=?1 AND sku_id=?2 AND status='approved' AND effective_date<=?3 \
                     ORDER BY effective_date DESC, decided_at DESC, id DESC LIMIT 1",
                )
                .bind(tenant_id.as_uuid().to_string())
                .bind(sku.as_uuid().to_string())
                .bind(&date)
                .fetch_optional(&self.pool)
                .await
                .map_err(InfraError::from)?
                .map(|row: (String, Option<String>)| (Some(row.0), row.1))
                .unwrap_or((None, None));
            if kind.as_deref() == Some(CostingMethodChangeKind::Request.as_str()) {
                return Ok(method.as_deref().and_then(CostingMethod::parse_setting));
            }
            // cancel 或无记录：回退租户级。
        }
        let value: Option<String> = sqlx::query_scalar(
            "SELECT target_method FROM costing_method_changes \
             WHERE tenant_id=?1 AND sku_id IS NULL AND change_kind='request' \
             AND status='approved' AND effective_date<=?2 \
             ORDER BY effective_date DESC, decided_at DESC, id DESC LIMIT 1",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(date)
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(value.as_deref().and_then(CostingMethod::parse_setting))
    }

    async fn has_effective_sku_override(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
        on_date: NaiveDate,
    ) -> Result<bool, DomainError> {
        let kind: Option<String> = sqlx::query_scalar(
            "SELECT change_kind FROM costing_method_changes \
             WHERE tenant_id=?1 AND sku_id=?2 AND status='approved' AND effective_date<=?3 \
             ORDER BY effective_date DESC, decided_at DESC, id DESC LIMIT 1",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(sku_id.as_uuid().to_string())
        .bind(on_date.format("%Y-%m-%d").to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(kind.as_deref() == Some(CostingMethodChangeKind::Request.as_str()))
    }
}
