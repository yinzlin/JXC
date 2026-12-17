#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{AssertSqlSafe, SqlitePool};

use jxc_domain::*;

use crate::{error::InfraError, sqlite::support};

pub struct SqliteMonthEndClosingRepository {
    pool: SqlitePool,
}

impl SqliteMonthEndClosingRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

fn qty(row: &sqlx::sqlite::SqliteRow, name: &str) -> Result<Qty4, InfraError> {
    Ok(Qty4::from_raw(support::integer(row, name)?))
}

fn money(row: &sqlx::sqlite::SqliteRow, name: &str) -> Result<Money4, InfraError> {
    Ok(Money4::from_raw(support::integer(row, name)?))
}

fn price(row: &sqlx::sqlite::SqliteRow, name: &str) -> Result<Price6, InfraError> {
    Ok(Price6::from_raw(support::integer(row, name)?))
}

fn map_line(row: &sqlx::sqlite::SqliteRow) -> Result<MonthlyIssueAdjustment, InfraError> {
    Ok(MonthlyIssueAdjustment {
        cost_flow_id: support::uuid(row, "cost_flow_id")?.into(),
        quantity: qty(row, "quantity")?,
        provisional_unit_cost: price(row, "provisional_unit_cost")?,
        provisional_amount: money(row, "provisional_amount")?,
        final_unit_cost: price(row, "final_unit_cost")?,
        final_amount: money(row, "final_amount")?,
        adjustment_amount: money(row, "adjustment_amount")?,
    })
}

fn map_closing(row: &sqlx::sqlite::SqliteRow) -> Result<MonthEndClosing, InfraError> {
    let status = MonthEndClosingStatus::parse(&support::text(row, "status")?)
        .ok_or_else(|| InfraError::message("无效月结状态"))?;
    Ok(MonthEndClosing {
        id: support::uuid(row, "id")?.into(),
        tenant_id: support::uuid(row, "tenant_id")?.into(),
        period: support::text(row, "period")?,
        warehouse_id: support::uuid(row, "warehouse_id")?.into(),
        sku_id: support::uuid(row, "sku_id")?.into(),
        status,
        opening_quantity: qty(row, "opening_qty")?,
        opening_amount: money(row, "opening_amount")?,
        receipt_quantity: qty(row, "receipt_qty")?,
        receipt_amount: money(row, "receipt_amount")?,
        available_quantity: qty(row, "available_qty")?,
        available_amount: money(row, "available_amount")?,
        final_average_cost: price(row, "final_avg_cost")?,
        issue_quantity: qty(row, "issue_qty")?,
        provisional_issue_amount: money(row, "provisional_issue_amount")?,
        final_issue_amount: money(row, "final_issue_amount")?,
        ending_quantity: qty(row, "ending_qty")?,
        ending_amount_before: money(row, "ending_amount_before")?,
        ending_amount_after: money(row, "ending_amount_after")?,
        inventory_adjustment_amount: money(row, "inventory_adjustment_amount")?,
        lines: Vec::new(),
        calculated_by: support::uuid(row, "calculated_by")?.into(),
        calculated_at: support::datetime(row, "calculated_at")?,
        reviewed_by: support::optional_uuid(row, "reviewed_by")?.map(Into::into),
        reviewed_at: support::optional_datetime(row, "reviewed_at")?,
        locked_by: support::optional_uuid(row, "locked_by")?.map(Into::into),
        locked_at: support::optional_datetime(row, "locked_at")?,
        reopened_by: support::optional_uuid(row, "reopened_by")?.map(Into::into),
        reopened_at: support::optional_datetime(row, "reopened_at")?,
        reason: support::optional_text(row, "reason")?,
        created_at: support::datetime(row, "created_at")?,
        updated_at: support::datetime(row, "updated_at")?,
    })
}

const CLOSING_COLUMNS: &str = "id,tenant_id,period,warehouse_id,sku_id,status, \
    opening_qty,opening_amount,receipt_qty,receipt_amount,available_qty,available_amount, \
    final_avg_cost,issue_qty,provisional_issue_amount,final_issue_amount,ending_qty, \
    ending_amount_before,ending_amount_after,inventory_adjustment_amount, \
    calculated_by,calculated_at,reviewed_by,reviewed_at,locked_by,locked_at, \
    reopened_by,reopened_at,reason,created_at,updated_at";

async fn load_lines(
    pool: &SqlitePool,
    tenant_id: TenantId,
    closing_id: MonthEndClosingId,
) -> Result<Vec<MonthlyIssueAdjustment>, InfraError> {
    let rows = sqlx::query(
        "SELECT cost_flow_id,quantity,provisional_unit_cost,provisional_amount, \
                final_unit_cost,final_amount,adjustment_amount \
         FROM month_end_adjustments WHERE tenant_id=?1 AND closing_id=?2 \
         ORDER BY created_at,cost_flow_id",
    )
    .bind(tenant_id.to_string())
    .bind(closing_id.to_string())
    .fetch_all(pool)
    .await?;
    rows.iter().map(map_line).collect()
}

async fn load_one(
    pool: &SqlitePool,
    tenant_id: TenantId,
    id: MonthEndClosingId,
) -> Result<Option<MonthEndClosing>, InfraError> {
    let row = sqlx::query(AssertSqlSafe(format!(
        "SELECT {CLOSING_COLUMNS} FROM month_end_closings WHERE tenant_id=?1 AND id=?2"
    )))
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(pool)
    .await?;
    match row {
        Some(row) => {
            let mut closing = map_closing(&row)?;
            closing.lines = load_lines(pool, tenant_id, closing.id).await?;
            Ok(Some(closing))
        }
        None => Ok(None),
    }
}

#[async_trait]
impl MonthEndClosingRepository for SqliteMonthEndClosingRepository {
    async fn create(&self, closing: &MonthEndClosing) -> Result<(), DomainError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        sqlx::query(
            "INSERT INTO month_end_closings \
             (id,tenant_id,period,warehouse_id,sku_id,status, \
              opening_qty,opening_amount,receipt_qty,receipt_amount,available_qty,available_amount, \
              final_avg_cost,issue_qty,provisional_issue_amount,final_issue_amount,ending_qty, \
              ending_amount_before,ending_amount_after,inventory_adjustment_amount, \
              calculated_by,calculated_at,reviewed_by,reviewed_at,locked_by,locked_at, \
              reopened_by,reopened_at,reason,created_at,updated_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20, \
                     ?21,?22,?23,?24,?25,?26,?27,?28,?29,?30,?31)",
        )
        .bind(closing.id.to_string())
        .bind(closing.tenant_id.to_string())
        .bind(&closing.period)
        .bind(closing.warehouse_id.to_string())
        .bind(closing.sku_id.to_string())
        .bind(closing.status.as_str())
        .bind(closing.opening_quantity.raw())
        .bind(closing.opening_amount.raw())
        .bind(closing.receipt_quantity.raw())
        .bind(closing.receipt_amount.raw())
        .bind(closing.available_quantity.raw())
        .bind(closing.available_amount.raw())
        .bind(closing.final_average_cost.raw())
        .bind(closing.issue_quantity.raw())
        .bind(closing.provisional_issue_amount.raw())
        .bind(closing.final_issue_amount.raw())
        .bind(closing.ending_quantity.raw())
        .bind(closing.ending_amount_before.raw())
        .bind(closing.ending_amount_after.raw())
        .bind(closing.inventory_adjustment_amount.raw())
        .bind(closing.calculated_by.to_string())
        .bind(support::timestamp(closing.calculated_at))
        .bind(closing.reviewed_by.map(|id| id.to_string()))
        .bind(closing.reviewed_at.map(support::timestamp))
        .bind(closing.locked_by.map(|id| id.to_string()))
        .bind(closing.locked_at.map(support::timestamp))
        .bind(closing.reopened_by.map(|id| id.to_string()))
        .bind(closing.reopened_at.map(support::timestamp))
        .bind(&closing.reason)
        .bind(support::timestamp(closing.created_at))
        .bind(support::timestamp(closing.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        for line in &closing.lines {
            sqlx::query(
                "INSERT INTO month_end_adjustments \
                 (id,tenant_id,closing_id,cost_flow_id,quantity,provisional_unit_cost, \
                  provisional_amount,final_unit_cost,final_amount,adjustment_amount,created_at) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            )
            .bind(MonthEndAdjustmentId::new().to_string())
            .bind(closing.tenant_id.to_string())
            .bind(closing.id.to_string())
            .bind(line.cost_flow_id.to_string())
            .bind(line.quantity.raw())
            .bind(line.provisional_unit_cost.raw())
            .bind(line.provisional_amount.raw())
            .bind(line.final_unit_cost.raw())
            .bind(line.final_amount.raw())
            .bind(line.adjustment_amount.raw())
            .bind(support::timestamp(closing.created_at))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn get(
        &self,
        tenant_id: TenantId,
        id: MonthEndClosingId,
    ) -> Result<Option<MonthEndClosing>, DomainError> {
        load_one(&self.pool, tenant_id, id)
            .await
            .map_err(DomainError::from)
    }

    async fn active(
        &self,
        tenant_id: TenantId,
        period: &str,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
    ) -> Result<Option<MonthEndClosing>, DomainError> {
        let row = sqlx::query(AssertSqlSafe(format!(
            "SELECT {CLOSING_COLUMNS} FROM month_end_closings \
             WHERE tenant_id=?1 AND period=?2 AND warehouse_id=?3 AND sku_id=?4 \
               AND status<>'reopened' ORDER BY created_at DESC, id DESC LIMIT 1"
        )))
        .bind(tenant_id.to_string())
        .bind(period)
        .bind(warehouse_id.to_string())
        .bind(sku_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        match row {
            Some(row) => {
                let mut closing = map_closing(&row)?;
                closing.lines = load_lines(&self.pool, tenant_id, closing.id).await?;
                Ok(Some(closing))
            }
            None => Ok(None),
        }
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        period: Option<&str>,
        warehouse_id: Option<WarehouseId>,
        sku_id: Option<SkuId>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<MonthEndClosing>, DomainError> {
        let warehouse = warehouse_id.map(|id| id.to_string());
        let sku = sku_id.map(|id| id.to_string());
        let filter = "tenant_id=?1 AND (?2 IS NULL OR period=?2) \
                      AND (?3 IS NULL OR warehouse_id=?3) \
                      AND (?4 IS NULL OR sku_id=?4)";
        let total: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM month_end_closings WHERE {filter}"
        )))
        .bind(tenant_id.to_string())
        .bind(period)
        .bind(&warehouse)
        .bind(&sku)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let rows = sqlx::query(AssertSqlSafe(format!(
            "SELECT {CLOSING_COLUMNS} FROM month_end_closings WHERE {filter} \
             ORDER BY created_at DESC, id DESC LIMIT ?5 OFFSET ?6"
        )))
        .bind(tenant_id.to_string())
        .bind(period)
        .bind(&warehouse)
        .bind(&sku)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let mut items = Vec::with_capacity(rows.len());
        for row in &rows {
            let mut closing = map_closing(row)?;
            closing.lines = load_lines(&self.pool, tenant_id, closing.id).await?;
            items.push(closing);
        }
        Ok(Page { items, total })
    }

    async fn transition(
        &self,
        tenant_id: TenantId,
        id: MonthEndClosingId,
        from: MonthEndClosingStatus,
        to: MonthEndClosingStatus,
        actor_id: UserId,
        reason: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<u64, DomainError> {
        let to_text = to.as_str();
        let result = sqlx::query(
            "UPDATE month_end_closings SET status=?4, \
             reviewed_by=CASE WHEN ?4='reviewed' THEN ?5 ELSE reviewed_by END, \
             reviewed_at=CASE WHEN ?4='reviewed' THEN ?7 ELSE reviewed_at END, \
             locked_by=CASE WHEN ?4='locked' THEN ?5 ELSE locked_by END, \
             locked_at=CASE WHEN ?4='locked' THEN ?7 ELSE locked_at END, \
             reopened_by=CASE WHEN ?4='reopened' THEN ?5 ELSE reopened_by END, \
             reopened_at=CASE WHEN ?4='reopened' THEN ?7 ELSE reopened_at END, \
             reason=CASE WHEN ?4='reopened' THEN ?6 ELSE reason END, \
             updated_at=?7 \
             WHERE tenant_id=?1 AND id=?2 AND status=?3",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .bind(from.as_str())
        .bind(to_text)
        .bind(actor_id.to_string())
        .bind(reason)
        .bind(support::timestamp(now))
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(result.rows_affected())
    }

    async fn reopen(
        &self,
        tenant_id: TenantId,
        id: MonthEndClosingId,
        actor_id: UserId,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<u64, DomainError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let result = sqlx::query(
            "UPDATE month_end_closings SET status='reopened', reopened_by=?3, \
             reopened_at=?4, reason=?5, updated_at=?4 \
             WHERE tenant_id=?1 AND id=?2 AND status='locked'",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .bind(actor_id.to_string())
        .bind(now)
        .bind(reason)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        let changed = result.rows_affected();
        if changed > 0 {
            sqlx::query(
                "UPDATE stock_cost_flows SET reversed=1 \
                 WHERE tenant_id=?1 AND closing_id=?2 AND reversed=0",
            )
            .bind(tenant_id.to_string())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(changed)
    }

    async fn load_calculation_input(
        &self,
        tenant_id: TenantId,
        period: &str,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
    ) -> Result<MonthlyAverageInput, DomainError> {
        let (start, end) = period_date_bounds(period)?;
        let start_text = start.and_hms_opt(0, 0, 0).unwrap().and_utc().to_rfc3339();
        let end_text = end.and_hms_opt(0, 0, 0).unwrap().and_utc().to_rfc3339();
        let tenant = tenant_id.to_string();
        let warehouse = warehouse_id.to_string();
        let sku = sku_id.to_string();

        let (opening_qty, opening_amount): (i64, i64) = sqlx::query_as(
            "SELECT \
             COALESCE(SUM(CASE WHEN direction='in' THEN qty WHEN direction='out' THEN -qty ELSE 0 END),0), \
             COALESCE(SUM(CASE WHEN direction='in' THEN amount WHEN direction='out' THEN -amount \
                                WHEN direction='adjust' THEN amount ELSE 0 END),0) \
             FROM stock_cost_flows \
             WHERE tenant_id=?1 AND warehouse_id=?2 AND sku_id=?3 \
               AND reversed=0 AND occurred_at<?4",
        )
        .bind(&tenant)
        .bind(&warehouse)
        .bind(&sku)
        .bind(&start_text)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;

        let (receipt_qty, receipt_amount): (i64, i64) = sqlx::query_as(
            "SELECT COALESCE(SUM(qty),0), COALESCE(SUM(amount),0) \
             FROM stock_cost_flows \
             WHERE tenant_id=?1 AND warehouse_id=?2 AND sku_id=?3 \
               AND direction='in' AND method='monthly_avg' AND reversed=0 \
               AND occurred_at>=?4 AND occurred_at<?5",
        )
        .bind(&tenant)
        .bind(&warehouse)
        .bind(&sku)
        .bind(&start_text)
        .bind(&end_text)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;

        let period_adjustment_amount: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(amount),0) FROM stock_cost_flows \
             WHERE tenant_id=?1 AND warehouse_id=?2 AND sku_id=?3 \
               AND direction='adjust' AND reversed=0 \
               AND occurred_at>=?4 AND occurred_at<?5",
        )
        .bind(&tenant)
        .bind(&warehouse)
        .bind(&sku)
        .bind(&start_text)
        .bind(&end_text)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;

        let issue_rows = sqlx::query(
            "SELECT id,qty,amount FROM stock_cost_flows \
             WHERE tenant_id=?1 AND warehouse_id=?2 AND sku_id=?3 \
               AND direction='out' AND method='monthly_avg' AND reversed=0 \
               AND occurred_at>=?4 AND occurred_at<?5 ORDER BY occurred_at,id",
        )
        .bind(&tenant)
        .bind(&warehouse)
        .bind(&sku)
        .bind(&start_text)
        .bind(&end_text)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let mut issues = Vec::with_capacity(issue_rows.len());
        for row in &issue_rows {
            issues.push(MonthlyIssueInput {
                cost_flow_id: support::uuid(row, "id")?.into(),
                quantity: Qty4::from_raw(support::integer(row, "qty")?),
                provisional_amount: Money4::from_raw(support::integer(row, "amount")?),
            });
        }

        Ok(MonthlyAverageInput {
            opening_quantity: Qty4::from_raw(opening_qty),
            opening_amount: Money4::from_raw(opening_amount),
            receipt_quantity: Qty4::from_raw(receipt_qty),
            receipt_amount: Money4::from_raw(receipt_amount),
            period_adjustment_amount: Money4::from_raw(period_adjustment_amount),
            issues,
        })
    }

    async fn load_batch_balances(
        &self,
        tenant_id: TenantId,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
    ) -> Result<Vec<MonthEndBatchBalance>, DomainError> {
        let rows = sqlx::query(
            "SELECT batch_no,qty,avg_cost FROM stocks \
             WHERE tenant_id=?1 AND warehouse_id=?2 AND sku_id=?3 AND qty>0 \
             ORDER BY batch_no",
        )
        .bind(tenant_id.to_string())
        .bind(warehouse_id.to_string())
        .bind(sku_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.iter()
            .map(|row| {
                Ok(MonthEndBatchBalance {
                    batch_no: support::text(row, "batch_no")?,
                    quantity: Qty4::from_raw(support::integer(row, "qty")?),
                    average_cost: Price6::from_raw(support::integer(row, "avg_cost")?),
                })
            })
            .collect::<Result<Vec<_>, InfraError>>()
            .map_err(DomainError::from)
    }

    async fn mark_adjustments_reversed(
        &self,
        tenant_id: TenantId,
        closing_id: MonthEndClosingId,
    ) -> Result<u64, DomainError> {
        let result = sqlx::query(
            "UPDATE stock_cost_flows SET reversed=1 \
             WHERE tenant_id=?1 AND closing_id=?2 AND reversed=0",
        )
        .bind(tenant_id.to_string())
        .bind(closing_id.to_string())
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(result.rows_affected())
    }
}
