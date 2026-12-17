#![cfg(feature = "postgres")]

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use sqlx::{FromRow, PgPool};

use jxc_domain::*;

use crate::error::InfraError;

pub struct PgCostingMethodChangeRepository {
    pool: PgPool,
}

impl PgCostingMethodChangeRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Debug, FromRow)]
struct ChangeRow {
    id: uuid::Uuid,
    tenant_id: uuid::Uuid,
    change_kind: String,
    sku_id: Option<uuid::Uuid>,
    target_method: Option<String>,
    effective_date: NaiveDate,
    status: String,
    reason: String,
    requested_by: uuid::Uuid,
    requested_at: DateTime<Utc>,
    decided_by: Option<uuid::Uuid>,
    decided_at: Option<DateTime<Utc>>,
    decision_reason: Option<String>,
    created_at: DateTime<Utc>,
}

const SENTINEL_SKU: &str = "00000000-0000-7000-8000-000000000000";

fn map_change(row: ChangeRow) -> Result<CostingMethodChange, InfraError> {
    let change_kind = CostingMethodChangeKind::parse(&row.change_kind)
        .ok_or_else(|| InfraError::message(format!("无效变更类型: {}", row.change_kind)))?;
    let target_method = row
        .target_method
        .as_deref()
        .and_then(CostingMethod::parse_setting);
    let status = CostingMethodChangeStatus::parse(&row.status)
        .ok_or_else(|| InfraError::message(format!("无效审批状态: {}", row.status)))?;
    Ok(CostingMethodChange {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        change_kind,
        sku_id: row.sku_id.map(Into::into),
        target_method,
        effective_date: row.effective_date,
        status,
        reason: row.reason,
        requested_by: row.requested_by.into(),
        requested_at: row.requested_at,
        decided_by: row.decided_by.map(Into::into),
        decided_at: row.decided_at,
        decision_reason: row.decision_reason,
        created_at: row.created_at,
    })
}

#[async_trait]
impl CostingMethodChangeRepository for PgCostingMethodChangeRepository {
    async fn create(&self, change: &CostingMethodChange) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO costing_method_changes \
             (id,tenant_id,change_kind,sku_id,target_method,effective_date,status,reason, \
              requested_by,requested_at,decided_by,decided_at,decision_reason,created_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
        )
        .bind(change.id.as_uuid())
        .bind(change.tenant_id.as_uuid())
        .bind(change.change_kind.as_str())
        .bind(change.sku_id.map(|id| id.as_uuid()))
        .bind(change.target_method.map(|method| method.as_setting_str()))
        .bind(change.effective_date)
        .bind(change.status.as_str())
        .bind(&change.reason)
        .bind(change.requested_by.as_uuid())
        .bind(change.requested_at)
        .bind(change.decided_by.map(|id| id.as_uuid()))
        .bind(change.decided_at)
        .bind(&change.decision_reason)
        .bind(change.created_at)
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
        let row: Option<ChangeRow> = sqlx::query_as(concat!(
            "SELECT id, tenant_id, change_kind, sku_id, target_method, effective_date, status, ",
            "reason, requested_by, requested_at, decided_by, decided_at, decision_reason, created_at ",
            "FROM costing_method_changes WHERE tenant_id=$1 AND id=$2"
        ))
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        row.map(map_change).transpose().map_err(Into::into)
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        sku_id: Option<SkuId>,
        status: Option<CostingMethodChangeStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<CostingMethodChange>, DomainError> {
        let status = status.map(|value| value.as_str());
        let sku = sku_id.map(|id| id.as_uuid());
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM costing_method_changes WHERE tenant_id=$1 \
             AND ($2::uuid IS NULL OR sku_id=$2) \
             AND ($3::text IS NULL OR status=$3)",
        )
        .bind(tenant_id.as_uuid())
        .bind(sku)
        .bind(status)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let rows: Vec<ChangeRow> = sqlx::query_as(concat!(
            "SELECT id, tenant_id, change_kind, sku_id, target_method, effective_date, status, ",
            "reason, requested_by, requested_at, decided_by, decided_at, decision_reason, created_at ",
            "FROM costing_method_changes WHERE tenant_id=$1 ",
            "AND ($2::uuid IS NULL OR sku_id=$2) ",
            "AND ($3::text IS NULL OR status=$3) ",
            "ORDER BY created_at DESC, id DESC LIMIT $4 OFFSET $5"
        ))
        .bind(tenant_id.as_uuid())
        .bind(sku)
        .bind(status)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(Page {
            items: rows
                .into_iter()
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
            "UPDATE costing_method_changes SET status=$3, decided_by=$4, decided_at=$5, \
             decision_reason=$6 WHERE tenant_id=$1 AND id=$2 AND status='pending'",
        )
        .bind(tenant_id.as_uuid())
        .bind(decision.id.as_uuid())
        .bind(decision.status.as_str())
        .bind(decision.decided_by.map(|id| id.as_uuid()))
        .bind(decision.decided_at)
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
        let key: uuid::Uuid = sku_id
            .map(|id| id.as_uuid())
            .unwrap_or_else(|| SENTINEL_SKU.parse().unwrap());
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM costing_method_changes \
             WHERE tenant_id=$1 AND COALESCE(sku_id,$2::uuid)=$2::uuid AND status='pending'",
        )
        .bind(tenant_id.as_uuid())
        .bind(key)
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
        if let Some(sku) = sku_id {
            let row: Option<(String, Option<String>)> = sqlx::query_as(
                "SELECT change_kind,target_method FROM costing_method_changes \
                 WHERE tenant_id=$1 AND sku_id=$2 AND status='approved' AND effective_date<=$3 \
                 ORDER BY effective_date DESC, decided_at DESC, id DESC LIMIT 1",
            )
            .bind(tenant_id.as_uuid())
            .bind(sku.as_uuid())
            .bind(on_date)
            .fetch_optional(&self.pool)
            .await
            .map_err(InfraError::from)?;
            match row {
                Some((kind, method)) if kind == CostingMethodChangeKind::Request.as_str() => {
                    return Ok(method.as_deref().and_then(CostingMethod::parse_setting));
                }
                // cancel 或无记录：回退租户级。
                _ => {}
            }
        }
        let value: Option<String> = sqlx::query_scalar(
            "SELECT target_method FROM costing_method_changes \
             WHERE tenant_id=$1 AND sku_id IS NULL AND change_kind='request' \
             AND status='approved' AND effective_date<=$2 \
             ORDER BY effective_date DESC, decided_at DESC, id DESC LIMIT 1",
        )
        .bind(tenant_id.as_uuid())
        .bind(on_date)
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
             WHERE tenant_id=$1 AND sku_id=$2 AND status='approved' AND effective_date<=$3 \
             ORDER BY effective_date DESC, decided_at DESC, id DESC LIMIT 1",
        )
        .bind(tenant_id.as_uuid())
        .bind(sku_id.as_uuid())
        .bind(on_date)
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(kind.as_deref() == Some(CostingMethodChangeKind::Request.as_str()))
    }
}
