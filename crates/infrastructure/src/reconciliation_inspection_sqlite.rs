#![cfg(feature = "sqlite")]

use std::collections::BTreeSet;

use async_trait::async_trait;
use jxc_application::{AppError, ReconciliationInspectionRepository};
use jxc_contracts::{
    Page, ReconciliationAlertDto, ReconciliationAlertQuery, ReconciliationRunDto,
    ReconciliationRunQuery,
};
use jxc_domain::{ReconciliationAlertId, TenantId, WarehouseId, ids::ReconciliationRunId};
use sqlx::{AssertSqlSafe, QueryBuilder, Row, Sqlite, SqlitePool};

use crate::{error::InfraError, sqlite::support};

pub struct SqliteReconciliationInspectionRepository {
    pool: SqlitePool,
}

impl SqliteReconciliationInspectionRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

fn map_run(row: &sqlx::sqlite::SqliteRow) -> Result<ReconciliationRunDto, InfraError> {
    Ok(ReconciliationRunDto {
        id: support::uuid(row, "id")?,
        tenant_id: support::uuid(row, "tenant_id")?,
        balanced: support::boolean(row, "balanced")?,
        stocks_scanned: support::integer(row, "stocks_scanned")?,
        flows_scanned: support::integer(row, "flows_scanned")?,
        cost_flows_scanned: support::integer(row, "cost_flows_scanned")?,
        issues_total: support::integer(row, "issues_total")?,
        quantity_issues: support::integer(row, "quantity_issues")?,
        cost_issues: support::integer(row, "cost_issues")?,
        flow_balance_issues: support::integer(row, "flow_balance_issues")?,
        orphan_flow_issues: support::integer(row, "orphan_flow_issues")?,
        truncated: support::boolean(row, "truncated")?,
        scanned_at: support::datetime(row, "scanned_at")?,
    })
}

fn map_alert(row: &sqlx::sqlite::SqliteRow) -> Result<ReconciliationAlertDto, InfraError> {
    Ok(ReconciliationAlertDto {
        id: support::uuid(row, "id")?,
        tenant_id: support::uuid(row, "tenant_id")?,
        run_id: support::uuid(row, "run_id")?,
        kind: support::text(row, "kind")?,
        warehouse_id: support::uuid(row, "warehouse_id")?,
        sku_id: support::uuid(row, "sku_id")?,
        sku_code: support::text(row, "sku_code")?,
        sku_name: support::text(row, "sku_name")?,
        batch_no: support::text(row, "batch_no")?,
        stock_id: support::optional_uuid(row, "stock_id")?,
        flow_id: support::optional_uuid(row, "flow_id")?,
        reference_type: support::optional_text(row, "reference_type")?,
        reference_id: support::optional_text(row, "reference_id")?,
        expected: support::text(row, "expected")?,
        actual: support::text(row, "actual")?,
        difference: support::text(row, "difference")?,
        message: support::text(row, "message")?,
        resolved: support::boolean(row, "resolved")?,
        resolved_at: support::optional_datetime(row, "resolved_at")?,
        created_at: support::datetime(row, "created_at")?,
    })
}

const RUN_COLUMNS: &str = "id,tenant_id,balanced,stocks_scanned,flows_scanned,cost_flows_scanned, \
     issues_total,quantity_issues,cost_issues,flow_balance_issues,orphan_flow_issues,truncated,scanned_at";
const ALERT_COLUMNS: &str = "id,tenant_id,run_id,kind,warehouse_id,sku_id,sku_code,sku_name,batch_no, \
     stock_id,flow_id,reference_type,reference_id,expected,actual,difference,message,resolved,resolved_at,created_at";

fn clamp_limit(limit: Option<i64>) -> i64 {
    limit.unwrap_or(50).clamp(1, 200)
}

#[async_trait]
impl ReconciliationInspectionRepository for SqliteReconciliationInspectionRepository {
    async fn list_tenant_ids(&self) -> Result<Vec<TenantId>, AppError> {
        let rows = sqlx::query_scalar::<_, String>("SELECT id FROM tenants ORDER BY id")
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        rows.into_iter()
            .map(|value| {
                uuid::Uuid::parse_str(&value)
                    .map(TenantId::from)
                    .map_err(|error| AppError::infrastructure(format!("无效租户 ID: {error}")))
            })
            .collect()
    }

    async fn list_all_warehouse_ids(
        &self,
        tenant_id: TenantId,
    ) -> Result<BTreeSet<WarehouseId>, AppError> {
        let rows = sqlx::query_scalar::<_, String>(
            "SELECT id FROM warehouses WHERE tenant_id=?1 AND active=1 ORDER BY id",
        )
        .bind(tenant_id.as_uuid().to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.into_iter()
            .map(|value| {
                uuid::Uuid::parse_str(&value)
                    .map(WarehouseId::from)
                    .map_err(|error| AppError::infrastructure(format!("无效仓库 ID: {error}")))
            })
            .collect()
    }

    async fn save_run(
        &self,
        tenant_id: TenantId,
        report: &jxc_contracts::StockReconciliationReportDto,
    ) -> Result<ReconciliationRunDto, AppError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let run_id = ReconciliationRunId::new();
        let run = ReconciliationRunDto {
            id: run_id.as_uuid(),
            tenant_id: tenant_id.as_uuid(),
            balanced: report.balanced,
            stocks_scanned: report.stocks_scanned,
            flows_scanned: report.flows_scanned,
            cost_flows_scanned: report.cost_flows_scanned,
            issues_total: report.issues_total,
            quantity_issues: report.quantity_issues,
            cost_issues: report.cost_issues,
            flow_balance_issues: report.flow_balance_issues,
            orphan_flow_issues: report.orphan_flow_issues,
            truncated: report.truncated,
            scanned_at: report.scanned_at,
        };
        sqlx::query(
            "INSERT INTO reconciliation_run \
             (id,tenant_id,balanced,stocks_scanned,flows_scanned,cost_flows_scanned,issues_total, \
              quantity_issues,cost_issues,flow_balance_issues,orphan_flow_issues,truncated,scanned_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        )
        .bind(run.id.to_string())
        .bind(run.tenant_id.to_string())
        .bind(i64::from(run.balanced))
        .bind(run.stocks_scanned)
        .bind(run.flows_scanned)
        .bind(run.cost_flows_scanned)
        .bind(run.issues_total)
        .bind(run.quantity_issues)
        .bind(run.cost_issues)
        .bind(run.flow_balance_issues)
        .bind(run.orphan_flow_issues)
        .bind(i64::from(run.truncated))
        .bind(support::timestamp(run.scanned_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        for issue in &report.issues {
            let alert_id = ReconciliationAlertId::new();
            sqlx::query(
                "INSERT INTO reconciliation_alert \
                 (id,tenant_id,run_id,kind,warehouse_id,sku_id,sku_code,sku_name,batch_no, \
                  stock_id,flow_id,reference_type,reference_id,expected,actual,difference,message, \
                  resolved,created_at) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,0,?18)",
            )
            .bind(alert_id.as_uuid().to_string())
            .bind(tenant_id.as_uuid().to_string())
            .bind(run.id.to_string())
            .bind(&issue.kind)
            .bind(issue.warehouse_id.to_string())
            .bind(issue.sku_id.to_string())
            .bind(&issue.sku_code)
            .bind(&issue.sku_name)
            .bind(&issue.batch_no)
            .bind(issue.stock_id.map(|value| value.to_string()))
            .bind(issue.flow_id.map(|value| value.to_string()))
            .bind(issue.reference_type.as_deref())
            .bind(issue.reference_id.as_deref())
            .bind(&issue.expected)
            .bind(&issue.actual)
            .bind(&issue.difference)
            .bind(&issue.message)
            .bind(support::timestamp(report.scanned_at))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(run)
    }

    async fn list_runs(
        &self,
        tenant_id: Option<TenantId>,
        query: &ReconciliationRunQuery,
    ) -> Result<Page<ReconciliationRunDto>, AppError> {
        let mut builder = QueryBuilder::<Sqlite>::new(
            "SELECT COUNT(*) AS total FROM reconciliation_run WHERE 1=1",
        );
        push_run_filters(&mut builder, tenant_id, query);
        let total = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_err(InfraError::from)?
            .try_get::<i64, _>("total")
            .map_err(InfraError::from)?;

        let mut builder = QueryBuilder::<Sqlite>::new(format!(
            "SELECT {RUN_COLUMNS} FROM reconciliation_run WHERE 1=1"
        ));
        push_run_filters(&mut builder, tenant_id, query);
        let limit = clamp_limit(query.limit);
        let offset = query.offset.unwrap_or(0).max(0);
        builder
            .push(" ORDER BY scanned_at DESC, id DESC LIMIT ")
            .push_bind(limit)
            .push(" OFFSET ")
            .push_bind(offset);
        let rows = builder
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        let items = rows.iter().map(map_run).collect::<Result<Vec<_>, _>>()?;
        Ok(Page::new(items, total, limit, offset))
    }

    async fn list_alerts(
        &self,
        tenant_id: Option<TenantId>,
        query: &ReconciliationAlertQuery,
    ) -> Result<Page<ReconciliationAlertDto>, AppError> {
        let mut builder =
            QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM reconciliation_alert WHERE 1=1");
        if let Some(tenant_id) = tenant_id {
            builder
                .push(" AND tenant_id=")
                .push_bind(tenant_id.as_uuid().to_string());
        }
        if let Some(kind) = &query.kind {
            builder.push(" AND kind=").push_bind(kind.clone());
        }
        if let Some(resolved) = query.resolved {
            builder
                .push(" AND resolved=")
                .push_bind(i64::from(resolved));
        }
        if let Some(warehouse_id) = query.warehouse_id {
            builder
                .push(" AND warehouse_id=")
                .push_bind(warehouse_id.to_string());
        }
        let total = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_err(InfraError::from)?
            .try_get::<i64, _>("COUNT(*)")
            .map_err(InfraError::from)?;

        let mut builder = QueryBuilder::<Sqlite>::new(format!(
            "SELECT {ALERT_COLUMNS} FROM reconciliation_alert WHERE 1=1"
        ));
        if let Some(tenant_id) = tenant_id {
            builder
                .push(" AND tenant_id=")
                .push_bind(tenant_id.as_uuid().to_string());
        }
        if let Some(kind) = &query.kind {
            builder.push(" AND kind=").push_bind(kind.clone());
        }
        if let Some(resolved) = query.resolved {
            builder
                .push(" AND resolved=")
                .push_bind(i64::from(resolved));
        }
        if let Some(warehouse_id) = query.warehouse_id {
            builder
                .push(" AND warehouse_id=")
                .push_bind(warehouse_id.to_string());
        }
        let limit = clamp_limit(query.limit);
        let offset = query.offset.unwrap_or(0).max(0);
        builder
            .push(" ORDER BY created_at DESC, id DESC LIMIT ")
            .push_bind(limit)
            .push(" OFFSET ")
            .push_bind(offset);
        let rows = builder
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        let items = rows.iter().map(map_alert).collect::<Result<Vec<_>, _>>()?;
        Ok(Page::new(items, total, limit, offset))
    }

    async fn resolve_alert(
        &self,
        tenant_id: TenantId,
        alert_id: ReconciliationAlertId,
        reason: &str,
    ) -> Result<ReconciliationAlertDto, AppError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let now = support::timestamp(chrono::Utc::now());
        let updated = sqlx::query(
            "UPDATE reconciliation_alert SET resolved=1, resolved_at=?3, resolve_reason=?4 \
             WHERE tenant_id=?1 AND id=?2 AND resolved=0",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(alert_id.as_uuid().to_string())
        .bind(&now)
        .bind(reason)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if updated.rows_affected() == 0 {
            return Err(AppError::not_found("告警不存在或已处理"));
        }
        let row = sqlx::query(AssertSqlSafe(
            format!(
                "SELECT {ALERT_COLUMNS} FROM reconciliation_alert WHERE tenant_id=?1 AND id=?2"
            )
            .as_str(),
        ))
        .bind(tenant_id.as_uuid().to_string())
        .bind(alert_id.as_uuid().to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::not_found("告警不存在"))?;
        let alert = map_alert(&row)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(alert)
    }
}

fn push_run_filters(
    builder: &mut QueryBuilder<Sqlite>,
    tenant_id: Option<TenantId>,
    query: &ReconciliationRunQuery,
) {
    if let Some(tenant_id) = tenant_id {
        builder
            .push(" AND tenant_id=")
            .push_bind(tenant_id.as_uuid().to_string());
    }
    if let Some(balanced) = query.balanced {
        builder
            .push(" AND balanced=")
            .push_bind(i64::from(balanced));
    }
}
