#![cfg(feature = "postgres")]

use std::collections::BTreeSet;

use async_trait::async_trait;
use jxc_application::{AppError, ReconciliationInspectionRepository};
use jxc_contracts::{
    Page, ReconciliationAlertDto, ReconciliationAlertQuery, ReconciliationRunDto,
    ReconciliationRunQuery, StockReconciliationReportDto,
};
use jxc_domain::{ReconciliationAlertId, ReconciliationRunId, TenantId, WarehouseId};
use sqlx::{AssertSqlSafe, PgPool, Postgres, QueryBuilder, Row};
use uuid::Uuid;

use crate::error::InfraError;

pub struct PgReconciliationInspectionRepository {
    pool: PgPool,
}

impl PgReconciliationInspectionRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

const RUN_COLUMNS: &str = "id,tenant_id,balanced,stocks_scanned,flows_scanned,cost_flows_scanned, \
     issues_total,quantity_issues,cost_issues,flow_balance_issues,orphan_flow_issues,truncated,scanned_at";
const ALERT_COLUMNS: &str = "id,tenant_id,run_id,kind,warehouse_id,sku_id,sku_code,sku_name,batch_no, \
     stock_id,flow_id,reference_type,reference_id,expected,actual,difference,message,resolved,resolved_at,created_at";

fn clamp_limit(limit: Option<i64>) -> i64 {
    limit.unwrap_or(50).clamp(1, 200)
}

fn map_run(row: &sqlx::postgres::PgRow) -> Result<ReconciliationRunDto, InfraError> {
    Ok(ReconciliationRunDto {
        id: row.try_get::<Uuid, _>("id")?,
        tenant_id: row.try_get::<Uuid, _>("tenant_id")?,
        balanced: row.try_get::<bool, _>("balanced")?,
        stocks_scanned: row.try_get::<i64, _>("stocks_scanned")?,
        flows_scanned: row.try_get::<i64, _>("flows_scanned")?,
        cost_flows_scanned: row.try_get::<i64, _>("cost_flows_scanned")?,
        issues_total: row.try_get::<i64, _>("issues_total")?,
        quantity_issues: row.try_get::<i64, _>("quantity_issues")?,
        cost_issues: row.try_get::<i64, _>("cost_issues")?,
        flow_balance_issues: row.try_get::<i64, _>("flow_balance_issues")?,
        orphan_flow_issues: row.try_get::<i64, _>("orphan_flow_issues")?,
        truncated: row.try_get::<bool, _>("truncated")?,
        scanned_at: row.try_get::<chrono::DateTime<chrono::Utc>, _>("scanned_at")?,
    })
}

fn map_alert(row: &sqlx::postgres::PgRow) -> Result<ReconciliationAlertDto, InfraError> {
    Ok(ReconciliationAlertDto {
        id: row.try_get::<Uuid, _>("id")?,
        tenant_id: row.try_get::<Uuid, _>("tenant_id")?,
        run_id: row.try_get::<Uuid, _>("run_id")?,
        kind: row.try_get::<String, _>("kind")?,
        warehouse_id: row.try_get::<Uuid, _>("warehouse_id")?,
        sku_id: row.try_get::<Uuid, _>("sku_id")?,
        sku_code: row.try_get::<String, _>("sku_code")?,
        sku_name: row.try_get::<String, _>("sku_name")?,
        batch_no: row.try_get::<String, _>("batch_no")?,
        stock_id: row.try_get::<Option<Uuid>, _>("stock_id")?,
        flow_id: row.try_get::<Option<Uuid>, _>("flow_id")?,
        reference_type: row.try_get::<Option<String>, _>("reference_type")?,
        reference_id: row.try_get::<Option<String>, _>("reference_id")?,
        expected: row.try_get::<String, _>("expected")?,
        actual: row.try_get::<String, _>("actual")?,
        difference: row.try_get::<String, _>("difference")?,
        message: row.try_get::<String, _>("message")?,
        resolved: row.try_get::<bool, _>("resolved")?,
        resolved_at: row.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("resolved_at")?,
        created_at: row.try_get::<chrono::DateTime<chrono::Utc>, _>("created_at")?,
    })
}

#[async_trait]
impl ReconciliationInspectionRepository for PgReconciliationInspectionRepository {
    async fn list_tenant_ids(&self) -> Result<Vec<TenantId>, AppError> {
        let rows = sqlx::query_scalar::<_, Uuid>("SELECT id FROM tenants ORDER BY id")
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        Ok(rows.into_iter().map(TenantId::from).collect())
    }

    async fn list_all_warehouse_ids(
        &self,
        tenant_id: TenantId,
    ) -> Result<BTreeSet<WarehouseId>, AppError> {
        let rows = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM warehouses WHERE tenant_id=$1 AND active=TRUE ORDER BY id",
        )
        .bind(tenant_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(rows.into_iter().map(WarehouseId::from).collect())
    }

    async fn save_run(
        &self,
        tenant_id: TenantId,
        report: &StockReconciliationReportDto,
    ) -> Result<ReconciliationRunDto, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)",
        )
        .bind(run.id)
        .bind(run.tenant_id)
        .bind(run.balanced)
        .bind(run.stocks_scanned)
        .bind(run.flows_scanned)
        .bind(run.cost_flows_scanned)
        .bind(run.issues_total)
        .bind(run.quantity_issues)
        .bind(run.cost_issues)
        .bind(run.flow_balance_issues)
        .bind(run.orphan_flow_issues)
        .bind(run.truncated)
        .bind(run.scanned_at)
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
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,FALSE,$18)",
            )
            .bind(alert_id.as_uuid())
            .bind(tenant_id.as_uuid())
            .bind(run.id)
            .bind(&issue.kind)
            .bind(issue.warehouse_id)
            .bind(issue.sku_id)
            .bind(&issue.sku_code)
            .bind(&issue.sku_name)
            .bind(&issue.batch_no)
            .bind(issue.stock_id)
            .bind(issue.flow_id)
            .bind(issue.reference_type.as_deref())
            .bind(issue.reference_id.as_deref())
            .bind(&issue.expected)
            .bind(&issue.actual)
            .bind(&issue.difference)
            .bind(&issue.message)
            .bind(report.scanned_at)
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
        let mut builder = QueryBuilder::<Postgres>::new(
            "SELECT COUNT(*) AS total FROM reconciliation_run WHERE 1=1",
        );
        if let Some(tenant_id) = tenant_id {
            builder
                .push(" AND tenant_id=")
                .push_bind(tenant_id.as_uuid());
        }
        if let Some(balanced) = query.balanced {
            builder.push(" AND balanced=").push_bind(balanced);
        }
        let total = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_err(InfraError::from)?
            .try_get::<i64, _>("total")
            .map_err(InfraError::from)?;

        let mut builder = QueryBuilder::<Postgres>::new(format!(
            "SELECT {RUN_COLUMNS} FROM reconciliation_run WHERE 1=1"
        ));
        if let Some(tenant_id) = tenant_id {
            builder
                .push(" AND tenant_id=")
                .push_bind(tenant_id.as_uuid());
        }
        if let Some(balanced) = query.balanced {
            builder.push(" AND balanced=").push_bind(balanced);
        }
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
        let mut builder = QueryBuilder::<Postgres>::new(
            "SELECT COUNT(*) AS total FROM reconciliation_alert WHERE 1=1",
        );
        push_alert_filters(&mut builder, tenant_id, query);
        let total = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_err(InfraError::from)?
            .try_get::<i64, _>("total")
            .map_err(InfraError::from)?;

        let mut builder = QueryBuilder::<Postgres>::new(format!(
            "SELECT {ALERT_COLUMNS} FROM reconciliation_alert WHERE 1=1"
        ));
        push_alert_filters(&mut builder, tenant_id, query);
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let result = sqlx::query(
            "UPDATE reconciliation_alert \
             SET resolved=TRUE, resolved_at=$3, resolve_reason=$4 \
             WHERE tenant_id=$1 AND id=$2 AND resolved=FALSE",
        )
        .bind(tenant_id.as_uuid())
        .bind(alert_id.as_uuid())
        .bind(chrono::Utc::now())
        .bind(reason)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if result.rows_affected() == 0 {
            return Err(AppError::not_found("告警不存在或已处理"));
        }
        let row = sqlx::query(AssertSqlSafe(
            format!(
                "SELECT {ALERT_COLUMNS} FROM reconciliation_alert WHERE tenant_id=$1 AND id=$2"
            )
            .as_str(),
        ))
        .bind(tenant_id.as_uuid())
        .bind(alert_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::not_found("告警不存在"))?;
        let alert = map_alert(&row)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(alert)
    }
}

fn push_alert_filters(
    builder: &mut QueryBuilder<Postgres>,
    tenant_id: Option<TenantId>,
    query: &ReconciliationAlertQuery,
) {
    if let Some(tenant_id) = tenant_id {
        builder
            .push(" AND tenant_id=")
            .push_bind(tenant_id.as_uuid());
    }
    if let Some(kind) = &query.kind {
        builder.push(" AND kind=").push_bind(kind.clone());
    }
    if let Some(resolved) = query.resolved {
        builder.push(" AND resolved=").push_bind(resolved);
    }
    if let Some(warehouse_id) = query.warehouse_id {
        builder.push(" AND warehouse_id=").push_bind(warehouse_id);
    }
}
