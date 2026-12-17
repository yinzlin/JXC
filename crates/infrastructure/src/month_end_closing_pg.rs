#![cfg(feature = "postgres")]

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::{AssertSqlSafe, FromRow, PgPool};

use jxc_domain::*;

use crate::error::InfraError;

pub struct PgMonthEndClosingRepository {
    pool: PgPool,
}

impl PgMonthEndClosingRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Debug, FromRow)]
struct ClosingRow {
    id: uuid::Uuid,
    tenant_id: uuid::Uuid,
    period: String,
    warehouse_id: uuid::Uuid,
    sku_id: uuid::Uuid,
    status: String,
    opening_qty: Decimal,
    opening_amount: Decimal,
    receipt_qty: Decimal,
    receipt_amount: Decimal,
    available_qty: Decimal,
    available_amount: Decimal,
    final_avg_cost: Decimal,
    issue_qty: Decimal,
    provisional_issue_amount: Decimal,
    final_issue_amount: Decimal,
    ending_qty: Decimal,
    ending_amount_before: Decimal,
    ending_amount_after: Decimal,
    inventory_adjustment_amount: Decimal,
    calculated_by: uuid::Uuid,
    calculated_at: DateTime<Utc>,
    reviewed_by: Option<uuid::Uuid>,
    reviewed_at: Option<DateTime<Utc>>,
    locked_by: Option<uuid::Uuid>,
    locked_at: Option<DateTime<Utc>>,
    reopened_by: Option<uuid::Uuid>,
    reopened_at: Option<DateTime<Utc>>,
    reason: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

fn map_closing(row: ClosingRow) -> Result<MonthEndClosing, InfraError> {
    let status = MonthEndClosingStatus::parse(&row.status)
        .ok_or_else(|| InfraError::message("无效月结状态"))?;
    Ok(MonthEndClosing {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        period: row.period,
        warehouse_id: row.warehouse_id.into(),
        sku_id: row.sku_id.into(),
        status,
        opening_quantity: Qty4::from_decimal(row.opening_qty)?,
        opening_amount: Money4::from_decimal(row.opening_amount)?,
        receipt_quantity: Qty4::from_decimal(row.receipt_qty)?,
        receipt_amount: Money4::from_decimal(row.receipt_amount)?,
        available_quantity: Qty4::from_decimal(row.available_qty)?,
        available_amount: Money4::from_decimal(row.available_amount)?,
        final_average_cost: Price6::from_decimal(row.final_avg_cost)?,
        issue_quantity: Qty4::from_decimal(row.issue_qty)?,
        provisional_issue_amount: Money4::from_decimal(row.provisional_issue_amount)?,
        final_issue_amount: Money4::from_decimal(row.final_issue_amount)?,
        ending_quantity: Qty4::from_decimal(row.ending_qty)?,
        ending_amount_before: Money4::from_decimal(row.ending_amount_before)?,
        ending_amount_after: Money4::from_decimal(row.ending_amount_after)?,
        inventory_adjustment_amount: Money4::from_decimal(row.inventory_adjustment_amount)?,
        lines: Vec::new(),
        calculated_by: row.calculated_by.into(),
        calculated_at: row.calculated_at,
        reviewed_by: row.reviewed_by.map(Into::into),
        reviewed_at: row.reviewed_at,
        locked_by: row.locked_by.map(Into::into),
        locked_at: row.locked_at,
        reopened_by: row.reopened_by.map(Into::into),
        reopened_at: row.reopened_at,
        reason: row.reason,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

const CLOSING_COLUMNS: &str = "id,tenant_id,period,warehouse_id,sku_id,status, \
    opening_qty,opening_amount,receipt_qty,receipt_amount,available_qty,available_amount, \
    final_avg_cost,issue_qty,provisional_issue_amount,final_issue_amount,ending_qty, \
    ending_amount_before,ending_amount_after,inventory_adjustment_amount, \
    calculated_by,calculated_at,reviewed_by,reviewed_at,locked_by,locked_at, \
    reopened_by,reopened_at,reason,created_at,updated_at";

async fn load_lines(
    pool: &PgPool,
    tenant_id: TenantId,
    closing_id: MonthEndClosingId,
) -> Result<Vec<MonthlyIssueAdjustment>, InfraError> {
    let rows: Vec<(
        uuid::Uuid,
        Decimal,
        Decimal,
        Decimal,
        Decimal,
        Decimal,
        Decimal,
    )> = sqlx::query_as(
        "SELECT cost_flow_id,quantity,provisional_unit_cost,provisional_amount, \
                final_unit_cost,final_amount,adjustment_amount \
         FROM month_end_adjustments WHERE tenant_id=$1 AND closing_id=$2 \
         ORDER BY created_at,cost_flow_id",
    )
    .bind(tenant_id.as_uuid())
    .bind(closing_id.as_uuid())
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(
            |(
                id,
                quantity,
                provisional_unit_cost,
                provisional_amount,
                final_unit_cost,
                final_amount,
                adjustment_amount,
            )| {
                Ok(MonthlyIssueAdjustment {
                    cost_flow_id: id.into(),
                    quantity: Qty4::from_decimal(quantity)?,
                    provisional_unit_cost: Price6::from_decimal(provisional_unit_cost)?,
                    provisional_amount: Money4::from_decimal(provisional_amount)?,
                    final_unit_cost: Price6::from_decimal(final_unit_cost)?,
                    final_amount: Money4::from_decimal(final_amount)?,
                    adjustment_amount: Money4::from_decimal(adjustment_amount)?,
                })
            },
        )
        .collect()
}

async fn load_one(
    pool: &PgPool,
    tenant_id: TenantId,
    id: MonthEndClosingId,
) -> Result<Option<MonthEndClosing>, InfraError> {
    let row: Option<ClosingRow> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT {CLOSING_COLUMNS} FROM month_end_closings WHERE tenant_id=$1 AND id=$2"
    )))
    .bind(tenant_id.as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(pool)
    .await?;
    match row {
        Some(row) => {
            let mut closing = map_closing(row)?;
            closing.lines = load_lines(pool, tenant_id, closing.id).await?;
            Ok(Some(closing))
        }
        None => Ok(None),
    }
}

#[async_trait]
impl MonthEndClosingRepository for PgMonthEndClosingRepository {
    async fn create(&self, closing: &MonthEndClosing) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        sqlx::query(
            "INSERT INTO month_end_closings \
             (id,tenant_id,period,warehouse_id,sku_id,status, \
              opening_qty,opening_amount,receipt_qty,receipt_amount,available_qty,available_amount, \
              final_avg_cost,issue_qty,provisional_issue_amount,final_issue_amount,ending_qty, \
              ending_amount_before,ending_amount_after,inventory_adjustment_amount, \
              calculated_by,calculated_at,reviewed_by,reviewed_at,locked_by,locked_at, \
              reopened_by,reopened_at,reason,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20, \
                     $21,$22,$23,$24,$25,$26,$27,$28,$29,$30,$31)",
        )
        .bind(closing.id.as_uuid())
        .bind(closing.tenant_id.as_uuid())
        .bind(&closing.period)
        .bind(closing.warehouse_id.as_uuid())
        .bind(closing.sku_id.as_uuid())
        .bind(closing.status.as_str())
        .bind(closing.opening_quantity.to_decimal())
        .bind(closing.opening_amount.to_decimal())
        .bind(closing.receipt_quantity.to_decimal())
        .bind(closing.receipt_amount.to_decimal())
        .bind(closing.available_quantity.to_decimal())
        .bind(closing.available_amount.to_decimal())
        .bind(closing.final_average_cost.to_decimal())
        .bind(closing.issue_quantity.to_decimal())
        .bind(closing.provisional_issue_amount.to_decimal())
        .bind(closing.final_issue_amount.to_decimal())
        .bind(closing.ending_quantity.to_decimal())
        .bind(closing.ending_amount_before.to_decimal())
        .bind(closing.ending_amount_after.to_decimal())
        .bind(closing.inventory_adjustment_amount.to_decimal())
        .bind(closing.calculated_by.as_uuid())
        .bind(closing.calculated_at)
        .bind(closing.reviewed_by.map(|id| id.as_uuid()))
        .bind(closing.reviewed_at)
        .bind(closing.locked_by.map(|id| id.as_uuid()))
        .bind(closing.locked_at)
        .bind(closing.reopened_by.map(|id| id.as_uuid()))
        .bind(closing.reopened_at)
        .bind(&closing.reason)
        .bind(closing.created_at)
        .bind(closing.updated_at)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        for line in &closing.lines {
            sqlx::query(
                "INSERT INTO month_end_adjustments \
                 (id,tenant_id,closing_id,cost_flow_id,quantity,provisional_unit_cost, \
                  provisional_amount,final_unit_cost,final_amount,adjustment_amount,created_at) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
            )
            .bind(MonthEndAdjustmentId::new().as_uuid())
            .bind(closing.tenant_id.as_uuid())
            .bind(closing.id.as_uuid())
            .bind(line.cost_flow_id.as_uuid())
            .bind(line.quantity.to_decimal())
            .bind(line.provisional_unit_cost.to_decimal())
            .bind(line.provisional_amount.to_decimal())
            .bind(line.final_unit_cost.to_decimal())
            .bind(line.final_amount.to_decimal())
            .bind(line.adjustment_amount.to_decimal())
            .bind(closing.created_at)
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
        let row: Option<ClosingRow> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT {CLOSING_COLUMNS} FROM month_end_closings \
             WHERE tenant_id=$1 AND period=$2 AND warehouse_id=$3 AND sku_id=$4 \
               AND status<>'reopened' ORDER BY created_at DESC, id DESC LIMIT 1"
        )))
        .bind(tenant_id.as_uuid())
        .bind(period)
        .bind(warehouse_id.as_uuid())
        .bind(sku_id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        match row {
            Some(row) => {
                let mut closing = map_closing(row)?;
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
        let filter = "tenant_id=$1 AND ($2::text IS NULL OR period=$2) \
                      AND ($3::uuid IS NULL OR warehouse_id=$3) \
                      AND ($4::uuid IS NULL OR sku_id=$4)";
        let total: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM month_end_closings WHERE {filter}"
        )))
        .bind(tenant_id.as_uuid())
        .bind(period)
        .bind(warehouse_id.map(|id| id.as_uuid()))
        .bind(sku_id.map(|id| id.as_uuid()))
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let rows: Vec<ClosingRow> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT {CLOSING_COLUMNS} FROM month_end_closings WHERE {filter} \
             ORDER BY created_at DESC, id DESC LIMIT $5 OFFSET $6"
        )))
        .bind(tenant_id.as_uuid())
        .bind(period)
        .bind(warehouse_id.map(|id| id.as_uuid()))
        .bind(sku_id.map(|id| id.as_uuid()))
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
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
            "UPDATE month_end_closings SET status=$4, \
             reviewed_by=CASE WHEN $4='reviewed' THEN $5 ELSE reviewed_by END, \
             reviewed_at=CASE WHEN $4='reviewed' THEN $7 ELSE reviewed_at END, \
             locked_by=CASE WHEN $4='locked' THEN $5 ELSE locked_by END, \
             locked_at=CASE WHEN $4='locked' THEN $7 ELSE locked_at END, \
             reopened_by=CASE WHEN $4='reopened' THEN $5 ELSE reopened_by END, \
             reopened_at=CASE WHEN $4='reopened' THEN $7 ELSE reopened_at END, \
             reason=CASE WHEN $4='reopened' THEN $6 ELSE reason END, \
             updated_at=$7 \
             WHERE tenant_id=$1 AND id=$2 AND status=$3",
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .bind(from.as_str())
        .bind(to_text)
        .bind(actor_id.as_uuid())
        .bind(reason)
        .bind(now)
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let result = sqlx::query(
            "UPDATE month_end_closings SET status='reopened', reopened_by=$3, \
             reopened_at=$4, reason=$5, updated_at=$4 \
             WHERE tenant_id=$1 AND id=$2 AND status='locked'",
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .bind(actor_id.as_uuid())
        .bind(now)
        .bind(reason)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        let changed = result.rows_affected();
        if changed > 0 {
            sqlx::query(
                "UPDATE stock_cost_flows SET reversed=TRUE \
                 WHERE tenant_id=$1 AND closing_id=$2 AND reversed=FALSE",
            )
            .bind(tenant_id.as_uuid())
            .bind(id.as_uuid())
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
        let start_at = start.and_hms_opt(0, 0, 0).unwrap().and_utc();
        let end_at = end.and_hms_opt(0, 0, 0).unwrap().and_utc();

        let (opening_qty, opening_amount): (Decimal, Decimal) = sqlx::query_as(
            "SELECT \
             COALESCE(SUM(CASE WHEN direction='in' THEN qty WHEN direction='out' THEN -qty ELSE 0 END),0), \
             COALESCE(SUM(CASE WHEN direction='in' THEN amount WHEN direction='out' THEN -amount \
                                WHEN direction='adjust' THEN amount ELSE 0 END),0) \
             FROM stock_cost_flows \
             WHERE tenant_id=$1 AND warehouse_id=$2 AND sku_id=$3 \
               AND reversed=FALSE AND occurred_at<$4",
        )
        .bind(tenant_id.as_uuid())
        .bind(warehouse_id.as_uuid())
        .bind(sku_id.as_uuid())
        .bind(start_at)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;

        let (receipt_qty, receipt_amount): (Decimal, Decimal) = sqlx::query_as(
            "SELECT COALESCE(SUM(qty),0), COALESCE(SUM(amount),0) \
             FROM stock_cost_flows \
             WHERE tenant_id=$1 AND warehouse_id=$2 AND sku_id=$3 \
               AND direction='in' AND method='monthly_avg' AND reversed=FALSE \
               AND occurred_at>=$4 AND occurred_at<$5",
        )
        .bind(tenant_id.as_uuid())
        .bind(warehouse_id.as_uuid())
        .bind(sku_id.as_uuid())
        .bind(start_at)
        .bind(end_at)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;

        let period_adjustment_amount: Decimal = sqlx::query_scalar(
            "SELECT COALESCE(SUM(amount),0) FROM stock_cost_flows \
             WHERE tenant_id=$1 AND warehouse_id=$2 AND sku_id=$3 \
               AND direction='adjust' AND reversed=FALSE \
               AND occurred_at>=$4 AND occurred_at<$5",
        )
        .bind(tenant_id.as_uuid())
        .bind(warehouse_id.as_uuid())
        .bind(sku_id.as_uuid())
        .bind(start_at)
        .bind(end_at)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;

        let issue_rows: Vec<(uuid::Uuid, Decimal, Decimal)> = sqlx::query_as(
            "SELECT id,qty,amount FROM stock_cost_flows \
             WHERE tenant_id=$1 AND warehouse_id=$2 AND sku_id=$3 \
               AND direction='out' AND method='monthly_avg' AND reversed=FALSE \
               AND occurred_at>=$4 AND occurred_at<$5 ORDER BY occurred_at,id",
        )
        .bind(tenant_id.as_uuid())
        .bind(warehouse_id.as_uuid())
        .bind(sku_id.as_uuid())
        .bind(start_at)
        .bind(end_at)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let issues = issue_rows
            .into_iter()
            .map(|(id, quantity, amount)| {
                Ok(MonthlyIssueInput {
                    cost_flow_id: id.into(),
                    quantity: Qty4::from_decimal(quantity)?,
                    provisional_amount: Money4::from_decimal(amount)?,
                })
            })
            .collect::<Result<Vec<_>, InfraError>>()?;

        Ok(MonthlyAverageInput {
            opening_quantity: Qty4::from_decimal(opening_qty)?,
            opening_amount: Money4::from_decimal(opening_amount)?,
            receipt_quantity: Qty4::from_decimal(receipt_qty)?,
            receipt_amount: Money4::from_decimal(receipt_amount)?,
            period_adjustment_amount: Money4::from_decimal(period_adjustment_amount)?,
            issues,
        })
    }

    async fn load_batch_balances(
        &self,
        tenant_id: TenantId,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
    ) -> Result<Vec<MonthEndBatchBalance>, DomainError> {
        let rows: Vec<(String, Decimal, Decimal)> = sqlx::query_as(
            "SELECT batch_no,qty,avg_cost FROM stocks \
             WHERE tenant_id=$1 AND warehouse_id=$2 AND sku_id=$3 AND qty>0 \
             ORDER BY batch_no",
        )
        .bind(tenant_id.as_uuid())
        .bind(warehouse_id.as_uuid())
        .bind(sku_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.into_iter()
            .map(|(batch_no, quantity, average_cost)| {
                Ok(MonthEndBatchBalance {
                    batch_no,
                    quantity: Qty4::from_decimal(quantity)?,
                    average_cost: Price6::from_decimal(average_cost)?,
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
            "UPDATE stock_cost_flows SET reversed=TRUE \
             WHERE tenant_id=$1 AND closing_id=$2 AND reversed=FALSE",
        )
        .bind(tenant_id.as_uuid())
        .bind(closing_id.as_uuid())
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(result.rows_affected())
    }
}
