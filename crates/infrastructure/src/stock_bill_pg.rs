#![cfg(feature = "postgres")]

use std::collections::{BTreeSet, HashMap};

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use sqlx::{FromRow, PgConnection, PgPool, Postgres, QueryBuilder};
use uuid::Uuid;

use jxc_application::{
    AppError, ExecuteStockBill, LedgerDirection, LedgerEntry, LedgerResult, ReceiveTransitBill,
    StockBillFilter, StockBillListItem, StockBillRepository, validate_entry,
};
use jxc_domain::*;

use crate::error::InfraError;

pub struct PgStockBillRepository {
    pool: PgPool,
}

impl PgStockBillRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Debug, FromRow)]
pub(crate) struct BillRow {
    id: Uuid,
    tenant_id: Uuid,
    bill_type: String,
    is_cost_adjust: bool,
    bill_no: String,
    bill_date: DateTime<Utc>,
    partner_id: Option<Uuid>,
    warehouse_id: Option<Uuid>,
    target_warehouse_id: Option<Uuid>,
    transit_warehouse_id: Option<Uuid>,
    status: String,
    source_bill_id: Option<Uuid>,
    legacy_order_id: Option<Uuid>,
    source_doc_no: Option<String>,
    remark: Option<String>,
    reason: Option<String>,
    responsible_employee_id: Option<Uuid>,
    version: i32,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct DetailRow {
    id: Uuid,
    tenant_id: Uuid,
    bill_id: Uuid,
    line_no: i32,
    sku_id: Uuid,
    batch_no: String,
    expire_date: Option<NaiveDate>,
    qty: Decimal,
    executed_qty: Decimal,
    counted_qty: Option<Decimal>,
    post_direction: Option<String>,
    unit_price: Option<Decimal>,
    amount: Option<Decimal>,
    cost_price: Option<Decimal>,
    cost_amount: Option<Decimal>,
    source_detail_id: Option<Uuid>,
    remark: Option<String>,
}

#[derive(Debug, FromRow)]
struct LockedStockRow {
    id: Uuid,
    qty: Decimal,
    reserved_qty: Decimal,
    avg_cost: Decimal,
    total_amount: Decimal,
    version: i32,
    expire_date: Option<NaiveDate>,
}

#[derive(Debug, FromRow)]
struct ReplayRow {
    stock_id: Uuid,
    qty: Decimal,
    total_amount: Decimal,
    avg_cost: Decimal,
}

#[async_trait]
impl StockBillRepository for PgStockBillRepository {
    async fn create(&self, bill: &StockBill, idempotency_key: &str) -> Result<StockBill, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        if let Some(existing) = find_idempotent_bill(
            &mut tx,
            bill.tenant_id,
            idempotency_key,
            "stock_bill.create",
            None,
        )
        .await?
        {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        if !reserve_bill_key(
            &mut tx,
            bill.tenant_id,
            idempotency_key,
            "stock_bill.create",
            &bill.id.to_string(),
        )
        .await?
        {
            let existing = find_idempotent_bill(
                &mut tx,
                bill.tenant_id,
                idempotency_key,
                "stock_bill.create",
                None,
            )
            .await?
            .ok_or_else(|| AppError::conflict("幂等记录不存在"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }

        if let Some(closed_period) =
            closed_period_for_date(&mut tx, bill.tenant_id, bill.bill_date).await?
        {
            return Err(closed_period_error(&closed_period));
        }

        let version = bill_version(bill.version)?;
        sqlx::query(
            "INSERT INTO stock_bills \
             (id,tenant_id,bill_type,bill_no,bill_date,partner_id,warehouse_id, \
              target_warehouse_id,transit_warehouse_id,status,source_bill_id,legacy_order_id, \
              source_doc_no,remark,reason,responsible_employee_id,version,created_at,updated_at, \
              is_cost_adjust) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20)",
        )
        .bind(bill.id.as_uuid())
        .bind(bill.tenant_id.as_uuid())
        .bind(stored_bill_type(bill.bill_type))
        .bind(&bill.bill_no)
        .bind(bill.bill_date)
        .bind(bill.partner_id.map(|id| id.as_uuid()))
        .bind(bill.warehouse_id.map(|id| id.as_uuid()))
        .bind(bill.target_warehouse_id.map(|id| id.as_uuid()))
        .bind(bill.transit_warehouse_id.map(|id| id.as_uuid()))
        .bind(bill.status.as_str())
        .bind(bill.source_bill_id.map(|id| id.as_uuid()))
        .bind(bill.legacy_order_id)
        .bind(&bill.source_doc_no)
        .bind(&bill.remark)
        .bind(&bill.reason)
        .bind(bill.responsible_employee_id.map(|id| id.as_uuid()))
        .bind(version)
        .bind(bill.created_at)
        .bind(bill.updated_at)
        .bind(bill.bill_type == StockBillType::CostAdjust)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        for line in &bill.details {
            let mut line = line.clone();
            if bill.bill_type == StockBillType::Check {
                let warehouse_id = bill
                    .warehouse_id
                    .ok_or_else(|| AppError::validation("盘点单缺少仓库"))?;
                let snapshot = sqlx::query_as::<_, (Decimal, Option<chrono::NaiveDate>)>(
                    "SELECT COALESCE((SELECT qty FROM stocks WHERE tenant_id=$1 \
                      AND warehouse_id=$2 AND sku_id=$3 AND batch_no=$4),0), \
                     (SELECT expire_date FROM stocks WHERE tenant_id=$1 \
                      AND warehouse_id=$2 AND sku_id=$3 AND batch_no=$4)",
                )
                .bind(bill.tenant_id.as_uuid())
                .bind(warehouse_id.as_uuid())
                .bind(line.sku_id.as_uuid())
                .bind(&line.batch_no)
                .fetch_one(&mut *tx)
                .await
                .map_err(InfraError::from)?;
                line.quantity = Qty4::from_decimal(snapshot.0)?;
                if line.expire_date.is_none() {
                    line.expire_date = snapshot.1;
                }
            }
            insert_detail(&mut tx, bill, &line).await?;
        }
        let saved = load_bill(&mut tx, bill.tenant_id, bill.id)
            .await?
            .ok_or_else(|| AppError::conflict("创建后单据不存在"))?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: StockBillId,
    ) -> Result<Option<StockBill>, AppError> {
        let mut connection = self.pool.acquire().await.map_err(InfraError::from)?;
        load_bill(&mut connection, tenant_id, id).await
    }

    async fn save_status(
        &self,
        bill: &StockBill,
        idempotency_key: &str,
    ) -> Result<StockBill, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let expected_reference = Some(bill.id);
        if let Some(existing) = find_idempotent_bill(
            &mut tx,
            bill.tenant_id,
            idempotency_key,
            "stock_bill.status",
            expected_reference,
        )
        .await?
        {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        if !reserve_bill_key(
            &mut tx,
            bill.tenant_id,
            idempotency_key,
            "stock_bill.status",
            &bill.id.to_string(),
        )
        .await?
        {
            let existing = find_idempotent_bill(
                &mut tx,
                bill.tenant_id,
                idempotency_key,
                "stock_bill.status",
                expected_reference,
            )
            .await?
            .ok_or_else(|| AppError::conflict("幂等记录不存在或单据引用不一致"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }

        if let Some(closed_period) =
            closed_period_for_bill(&mut tx, bill.tenant_id, bill.id).await?
        {
            return Err(closed_period_error(&closed_period));
        }

        let current = load_bill(&mut tx, bill.tenant_id, bill.id)
            .await?
            .ok_or_else(|| AppError::not_found("库存单据不存在"))?;
        current.status.transition(bill.status)?;
        let version = bill_version(bill.version)?;
        let result = sqlx::query(
            "UPDATE stock_bills SET status=$3,version=version+1,updated_at=$4 \
             WHERE tenant_id=$1 AND id=$2 AND version=$5",
        )
        .bind(bill.tenant_id.as_uuid())
        .bind(bill.id.as_uuid())
        .bind(bill.status.as_str())
        .bind(bill.updated_at)
        .bind(version)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if result.rows_affected() != 1 {
            return Err(AppError::conflict("单据已被其他操作修改，请重新加载"));
        }
        let saved = load_bill(&mut tx, bill.tenant_id, bill.id)
            .await?
            .ok_or_else(|| AppError::conflict("状态更新后单据不存在"))?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    /// The bill header lock serializes executions of one bill in PostgreSQL.
    /// Warehouse permission and period checks remain the caller's responsibility.
    async fn execute(
        &self,
        tenant_id: TenantId,
        command: ExecuteStockBill,
    ) -> Result<StockBill, AppError> {
        let command = &command;
        if command.idempotency_key.trim().is_empty() {
            return Err(AppError::validation("执行单据需要 Idempotency-Key"));
        }
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;

        let header = sqlx::query_as::<_, BillRow>(
            "SELECT * FROM stock_bills WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(tenant_id.as_uuid())
        .bind(command.bill_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::from(DomainError::not_found("库存单据不存在")))?;
        let details = load_details(&mut tx, tenant_id, command.bill_id, true).await?;
        let mut bill = map_bill(header, details)?;

        if execution_exists_for_bill(
            &mut tx,
            tenant_id,
            command.bill_id,
            &command.idempotency_key,
        )
        .await?
        {
            // Replay must succeed even after the bill reached closed/void.
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(bill);
        }

        // Period lock: a closed accounting period must reject new postings.
        if let Some(closed_period) =
            closed_period_for_bill(&mut tx, tenant_id, command.bill_id).await?
        {
            return Err(closed_period_error(&closed_period));
        }

        if !matches!(
            bill.status,
            StockBillStatus::Approved | StockBillStatus::Executing
        ) {
            return Err(AppError::from(DomainError::InvalidState {
                actual: bill.status.as_str().into(),
                expected: "approved 或 executing".into(),
            }));
        }

        if matches!(
            bill.bill_type,
            StockBillType::Transfer
                | StockBillType::Check
                | StockBillType::Damage
                | StockBillType::ReturnIn
                | StockBillType::ReturnOut
        ) {
            let expected_version = bill_version(bill.version)?;
            let result = execute_special(&mut tx, &mut bill, command, expected_version).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(result);
        }

        let is_cost_adjust_type = bill.bill_type == StockBillType::CostAdjust;
        let requested: HashMap<StockBillDetailId, Qty4> = if command.lines.is_empty() {
            bill.details
                .iter()
                .map(|line| {
                    (
                        line.id,
                        if is_cost_adjust_type {
                            if line.executed_quantity.raw() == 0 {
                                line.quantity
                            } else {
                                Qty4::ZERO
                            }
                        } else {
                            line.remaining_quantity().unwrap_or(Qty4::ZERO)
                        },
                    )
                })
                .filter(|(_, quantity)| quantity.raw() > 0)
                .collect()
        } else {
            command
                .lines
                .iter()
                .map(|line| (line.detail_id, line.quantity))
                .collect()
        };

        if requested.is_empty() {
            if execution_exists_for_bill(
                &mut tx,
                tenant_id,
                command.bill_id,
                &command.idempotency_key,
            )
            .await?
            {
                tx.commit().await.map_err(InfraError::from)?;
                return Ok(bill);
            }
            return Err(AppError::validation("没有可执行的剩余数量"));
        }

        for detail_id in requested.keys() {
            if !bill.details.iter().any(|line| line.id == *detail_id) {
                return Err(AppError::validation("执行明细不属于该单据"));
            }
        }

        let direction = match bill.bill_type.direction() {
            BillDirection::In => LedgerDirection::In,
            BillDirection::Out => LedgerDirection::Out,
            BillDirection::Adjust => LedgerDirection::Adjust,
            BillDirection::Mixed => {
                return Err(AppError::validation(
                    "调拨/盘点/报损必须使用专用执行路径，不能按单一方向过账",
                ));
            }
        };
        let warehouse_id = bill
            .warehouse_id
            .ok_or_else(|| AppError::validation("单据缺少记账仓库"))?;
        let executed_at = bill.updated_at;
        let mut executed_any = false;

        for line in &mut bill.details {
            let is_cost_adjust = bill.bill_type == StockBillType::CostAdjust;
            let Some(&quantity) = requested.get(&line.id) else {
                continue;
            };
            if execution_exists(&mut tx, tenant_id, &command.idempotency_key, line.id).await? {
                continue;
            }
            if is_cost_adjust {
                if line.executed_quantity.raw() > 0 {
                    return Err(AppError::conflict(format!(
                        "成本调整行 {} 已执行，不能重复调整；如需更正请新建调整单或反审核原单",
                        line.line_no
                    )));
                }
                if line.unit_price.is_none() {
                    return Err(AppError::validation(format!(
                        "成本调整行 {} 必须在 unit_price 中给出目标新均价",
                        line.line_no
                    )));
                }
            } else if quantity.raw() <= 0 || quantity > line.remaining_quantity()? {
                return Err(AppError::validation(format!(
                    "单据行 {} 的执行数量超过剩余数量",
                    line.line_no
                )));
            }

            let entry = LedgerEntry {
                tenant_id,
                warehouse_id,
                sku_id: line.sku_id,
                batch_no: line.batch_no.clone(),
                expire_date: line.expire_date,
                direction,
                movement_type: bill.bill_type.as_str().into(),
                quantity: if is_cost_adjust { Qty4::ZERO } else { quantity },
                unit_cost: line.unit_price.unwrap_or(Price6::ZERO),
                cost_override: None,
                cost_layer_id: None,
                allow_negative_stock: false,
                expired_release: command.release_expired,
                released_reserved_quantity: Qty4::ZERO,
                reference_type: "stock_bill".into(),
                reference_id: bill.id.to_string(),
                bill_id: Some(bill.id),
                bill_detail_id: Some(line.id),
                source_line_key: format!("{}:{}", line.id, command.idempotency_key),
                request_key: command.idempotency_key.clone(),
                occurred_at: executed_at,
            };
            let posted = post_bill_entry(&mut tx, &entry, bill.id, line.id).await?;

            line.cost_amount = Some(
                line.cost_amount
                    .unwrap_or(Money4::ZERO)
                    .checked_add(posted.cost_amount)?,
            );
            line.record_execution(if is_cost_adjust {
                line.quantity
            } else {
                quantity
            })?;
            if line.executed_quantity.raw() > 0 {
                line.cost_price = Some(Price6::from_amount_and_qty(
                    line.cost_amount.unwrap_or(Money4::ZERO),
                    line.executed_quantity,
                )?);
            }

            let updated = sqlx::query(
                "UPDATE stock_bill_details SET executed_qty=$3,cost_price=$4,cost_amount=$5 \
                 WHERE tenant_id=$1 AND id=$2",
            )
            .bind(tenant_id.as_uuid())
            .bind(line.id.as_uuid())
            .bind(line.executed_quantity.to_decimal())
            .bind(line.cost_price.map(Price6::to_decimal))
            .bind(line.cost_amount.map(Money4::to_decimal))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            if updated.rows_affected() != 1 {
                return Err(AppError::conflict("库存单据明细更新失败"));
            }

            sqlx::query(
                "INSERT INTO stock_bill_executions \
                 (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount, \
                  idempotency_key,executed_at,stock_flow_id,stock_cost_flow_id) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
            )
            .bind(StockFlowId::new().as_uuid())
            .bind(tenant_id.as_uuid())
            .bind(bill.id.as_uuid())
            .bind(line.id.as_uuid())
            .bind(direction.as_str())
            .bind(if is_cost_adjust {
                Decimal::ZERO
            } else {
                quantity.to_decimal()
            })
            .bind(posted.cost_amount.to_decimal())
            .bind(&command.idempotency_key)
            .bind(executed_at)
            .bind(posted.stock_flow_id.map(|id| id.as_uuid()))
            .bind(posted.stock_cost_flow_id.map(|id| id.as_uuid()))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            executed_any = true;
        }

        if !executed_any {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(bill);
        }

        let expected_version = bill_version(bill.version)?;
        bill.status = if bill.all_lines_executed() {
            StockBillStatus::Closed
        } else {
            StockBillStatus::Executing
        };
        bill.version += 1;
        bill.updated_at = Utc::now();
        let updated = sqlx::query(
            "UPDATE stock_bills SET status=$3,version=version+1,updated_at=$4 \
             WHERE tenant_id=$1 AND id=$2 AND version=$5",
        )
        .bind(tenant_id.as_uuid())
        .bind(bill.id.as_uuid())
        .bind(bill.status.as_str())
        .bind(bill.updated_at)
        .bind(expected_version)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if updated.rows_affected() != 1 {
            return Err(AppError::conflict("单据已被其他操作修改，请重新加载"));
        }

        tx.commit().await.map_err(InfraError::from)?;
        Ok(bill)
    }

    async fn reverse_execute(
        &self,
        tenant_id: TenantId,
        bill_id: StockBillId,
        actor_id: UserId,
        idempotency_key: &str,
    ) -> Result<StockBill, AppError> {
        if idempotency_key.trim().is_empty() {
            return Err(AppError::validation("反审核需要 Idempotency-Key"));
        }
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let bill = super::stock_bill_reverse_pg::reverse_execute(
            &mut tx,
            tenant_id,
            bill_id,
            actor_id,
            idempotency_key,
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(bill)
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        readable_warehouse_ids: &BTreeSet<WarehouseId>,
        filter: StockBillFilter,
        pagination: Pagination,
    ) -> Result<Page<StockBillListItem>, AppError> {
        if readable_warehouse_ids.is_empty() {
            return Ok(Page {
                items: Vec::new(),
                total: 0,
            });
        }
        let mut count = QueryBuilder::<Postgres>::new("SELECT COUNT(*) FROM stock_bills b WHERE ");
        push_filters(&mut count, tenant_id, readable_warehouse_ids, &filter);
        let total: i64 = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(InfraError::from)?;

        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT b.*, \
               (SELECT COUNT(*) FROM stock_bill_details d \
                WHERE d.tenant_id=b.tenant_id AND d.bill_id=b.id) AS detail_count, \
               COALESCE((SELECT SUM(d.amount) FROM stock_bill_details d \
                WHERE d.tenant_id=b.tenant_id AND d.bill_id=b.id),0) AS total_amount, \
               COALESCE((SELECT SUM(d.cost_amount) FROM stock_bill_details d \
                WHERE d.tenant_id=b.tenant_id AND d.bill_id=b.id),0) AS total_cost_amount \
             FROM stock_bills b WHERE ",
        );
        push_filters(&mut query, tenant_id, readable_warehouse_ids, &filter);
        query
            .push(" ORDER BY b.bill_date DESC,b.id DESC LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build_query_as::<BillListRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let details = sqlx::query_as::<_, DetailRow>(
                "SELECT * FROM stock_bill_details WHERE tenant_id=$1 AND bill_id=$2 ORDER BY line_no",
            )
            .bind(tenant_id.as_uuid())
            .bind(row.header.id)
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
            let details = details
                .into_iter()
                .map(map_detail)
                .collect::<Result<Vec<_>, _>>()?;
            let total_amount = Money4::from_decimal(row.total_amount)?;
            let total_cost_amount = Money4::from_decimal(row.total_cost_amount)?;
            items.push(StockBillListItem {
                bill: map_bill(row.header, details)?,
                detail_count: row.detail_count,
                total_amount,
                total_cost_amount,
            });
        }
        Ok(Page { items, total })
    }

    async fn receive_transit(
        &self,
        tenant_id: TenantId,
        command: ReceiveTransitBill,
    ) -> Result<StockBill, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let row = sqlx::query_as::<_, BillRow>(
            "SELECT * FROM stock_bills WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(tenant_id.as_uuid())
        .bind(command.bill_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::from(DomainError::not_found("库存单据不存在")))?;
        let mut bill = map_bill(
            row,
            load_details(&mut tx, tenant_id, command.bill_id, true).await?,
        )?;
        let expected_version = bill_version(bill.version)?;
        if bill.bill_type != StockBillType::Transfer || bill.transit_warehouse_id.is_none() {
            return Err(AppError::validation("只有在途调拨单可以确认到货"));
        }
        let existing: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM stock_bill_executions \
             WHERE tenant_id=$1 AND bill_id=$2 \
               AND idempotency_key IN ($3, $3 || ':shortage')",
        )
        .bind(tenant_id.as_uuid())
        .bind(command.bill_id.as_uuid())
        .bind(&command.idempotency_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if existing > 0 {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(bill);
        }
        if let Some(closed_period) =
            closed_period_for_bill(&mut tx, tenant_id, command.bill_id).await?
        {
            return Err(closed_period_error(&closed_period));
        }
        if !matches!(
            bill.status,
            StockBillStatus::Approved | StockBillStatus::Executing
        ) {
            return Err(AppError::from(DomainError::InvalidState {
                actual: bill.status.as_str().into(),
                expected: "approved 或 executing".into(),
            }));
        }
        let transit = bill
            .transit_warehouse_id
            .ok_or_else(|| AppError::validation("在途调拨缺少在途仓"))?;
        let target = bill
            .target_warehouse_id
            .ok_or_else(|| AppError::validation("调拨单缺少目标仓库"))?;
        let bill_id = bill.id;
        let occurred_at = Utc::now();

        let mut in_transit_by_line = HashMap::new();
        let mut shipped_any = false;
        for line in &bill.details {
            let shipped = stage_qty(&mut tx, tenant_id, line.id, "ship").await?;
            if shipped.raw() > 0 {
                shipped_any = true;
            }
            let received = stage_qty(&mut tx, tenant_id, line.id, "receive").await?;
            let shorted = stage_qty(&mut tx, tenant_id, line.id, "shortage").await?;
            let in_transit = shipped
                .checked_sub(received)
                .and_then(|value| value.checked_sub(shorted))
                .map_err(AppError::from)?;
            in_transit_by_line.insert(line.id, in_transit);
        }
        if !shipped_any {
            return Err(AppError::conflict(
                "调拨单尚未发货，不能确认到货或核销在途差异",
            ));
        }
        let requested: HashMap<StockBillDetailId, Qty4> = if command.lines.is_empty() {
            in_transit_by_line
                .iter()
                .map(|(id, qty)| (*id, if command.shortage { Qty4::ZERO } else { *qty }))
                .collect()
        } else {
            let mut scoped = HashMap::new();
            for line in &command.lines {
                let Some(&in_transit) = in_transit_by_line.get(&line.detail_id) else {
                    return Err(AppError::validation("到货明细不属于当前单据"));
                };
                if scoped.insert(line.detail_id, line.quantity).is_some() {
                    return Err(AppError::validation("同一到货明细不能重复出现"));
                }
                if line.quantity.raw() < 0 || line.quantity > in_transit {
                    return Err(AppError::validation(format!(
                        "到货数量超过在途数量 {in_transit}"
                    )));
                }
            }
            scoped
        };
        if !in_transit_by_line.values().any(|qty| qty.raw() > 0) {
            return Err(AppError::validation("没有待确认的在途数量"));
        }
        if !command.shortage && !requested.values().any(|qty| qty.raw() > 0) {
            return Err(AppError::validation("到货数量必须大于 0"));
        }

        for line in &mut bill.details {
            let Some(&want) = requested.get(&line.id) else {
                continue;
            };
            let in_transit = in_transit_by_line[&line.id];
            if want.raw() > 0 {
                let out_entry = special_entry(
                    tenant_id,
                    bill_id,
                    StockBillType::Transfer,
                    occurred_at,
                    line,
                    &command.idempotency_key,
                    transit,
                    LedgerDirection::Out,
                    want,
                    Price6::ZERO,
                    "receive",
                    command.release_expired,
                );
                let posted = post_bill_entry(&mut tx, &out_entry, bill_id, line.id).await?;
                let in_entry = special_entry(
                    tenant_id,
                    bill_id,
                    StockBillType::Transfer,
                    occurred_at,
                    line,
                    &command.idempotency_key,
                    target,
                    LedgerDirection::In,
                    want,
                    posted.cost_unit_price,
                    "receive",
                    false,
                );
                post_bill_entry(&mut tx, &in_entry, bill_id, line.id).await?;
                sqlx::query(
                    "INSERT INTO stock_bill_executions \
                     (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount, \
                      idempotency_key,executed_at,stage) \
                     VALUES ($1,$2,$3,$4,'in',$5,$6,$7,$8,'receive')",
                )
                .bind(StockFlowId::new().as_uuid())
                .bind(tenant_id.as_uuid())
                .bind(bill_id.as_uuid())
                .bind(line.id.as_uuid())
                .bind(want.to_decimal())
                .bind(posted.cost_amount.to_decimal())
                .bind(&command.idempotency_key)
                .bind(occurred_at)
                .execute(&mut *tx)
                .await
                .map_err(InfraError::from)?;
            }
            if command.shortage {
                let left = in_transit.checked_sub(want).map_err(AppError::from)?;
                if left.raw() > 0 {
                    let loss_entry = special_entry(
                        tenant_id,
                        bill_id,
                        StockBillType::Transfer,
                        occurred_at,
                        line,
                        &command.idempotency_key,
                        transit,
                        LedgerDirection::Out,
                        left,
                        Price6::ZERO,
                        "shortage",
                        command.release_expired,
                    );
                    let posted = post_bill_entry(&mut tx, &loss_entry, bill_id, line.id).await?;
                    sqlx::query(
                        "INSERT INTO stock_bill_executions \
                         (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount, \
                          idempotency_key,executed_at,stage) \
                         VALUES ($1,$2,$3,$4,'out',$5,$6,$7,$8,'shortage')",
                    )
                    .bind(StockFlowId::new().as_uuid())
                    .bind(tenant_id.as_uuid())
                    .bind(bill_id.as_uuid())
                    .bind(line.id.as_uuid())
                    .bind(left.to_decimal())
                    .bind(posted.cost_amount.to_decimal())
                    .bind(format!("{}:shortage", command.idempotency_key))
                    .bind(occurred_at)
                    .execute(&mut *tx)
                    .await
                    .map_err(InfraError::from)?;
                }
            }
        }

        let mut settled = true;
        for line in &bill.details {
            let shipped = stage_qty(&mut tx, tenant_id, line.id, "ship").await?;
            let received = stage_qty(&mut tx, tenant_id, line.id, "receive").await?;
            let shorted = stage_qty(&mut tx, tenant_id, line.id, "shortage").await?;
            if shipped != received.checked_add(shorted).map_err(AppError::from)? {
                settled = false;
                break;
            }
        }
        bill.status = if settled {
            StockBillStatus::Closed
        } else {
            StockBillStatus::Executing
        };
        bill.version += 1;
        bill.updated_at = occurred_at;
        let updated = sqlx::query(
            "UPDATE stock_bills SET status=$3,version=version+1,updated_at=$4 \
             WHERE tenant_id=$1 AND id=$2 AND version=$5",
        )
        .bind(tenant_id.as_uuid())
        .bind(bill_id.as_uuid())
        .bind(bill.status.as_str())
        .bind(bill.updated_at)
        .bind(expected_version)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if updated.rows_affected() != 1 {
            return Err(AppError::conflict("单据已被其他操作修改，请重新加载"));
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(bill)
    }

    async fn default_transit_warehouse(
        &self,
        tenant_id: TenantId,
    ) -> Result<Option<WarehouseId>, AppError> {
        let raw: Option<String> = sqlx::query_scalar(
            "SELECT value_json::text FROM system_settings \
             WHERE tenant_id=$1 AND setting_key='transfer.transit_warehouse_id'",
        )
        .bind(tenant_id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let Some(raw) = raw else {
            return Ok(None);
        };
        let parsed: serde_json::Value = serde_json::from_str(&raw)
            .map_err(|error| AppError::infrastructure(format!("在途仓配置无效: {error}")))?;
        let Some(text) = parsed.as_str() else {
            return Ok(None);
        };
        if text.trim().is_empty() {
            return Ok(None);
        }
        let id: Uuid = text
            .parse()
            .map_err(|_| AppError::infrastructure("在途仓配置不是有效 UUID"))?;
        Ok(Some(WarehouseId::from_uuid(id)))
    }

    async fn recount_check(
        &self,
        tenant_id: TenantId,
        bill_id: StockBillId,
    ) -> Result<(StockBill, Vec<jxc_application::RecountLine>), AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let row = sqlx::query_as::<_, BillRow>(
            "SELECT * FROM stock_bills WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(tenant_id.as_uuid())
        .bind(bill_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::from(DomainError::not_found("库存单据不存在")))?;
        let mut bill = map_bill(row, load_details(&mut tx, tenant_id, bill_id, true).await?)?;
        if bill.bill_type != StockBillType::Check {
            return Err(AppError::validation("只有盘点单可以重算快照"));
        }
        if let Some(closed_period) = closed_period_for_bill(&mut tx, tenant_id, bill_id).await? {
            return Err(closed_period_error(&closed_period));
        }
        if !matches!(
            bill.status,
            StockBillStatus::Submitted | StockBillStatus::Approved
        ) || bill
            .details
            .iter()
            .any(|line| line.counted_quantity.is_some())
        {
            return Err(AppError::conflict(
                "仅已提交/已审核且尚未录入实盘的盘点单可以重算",
            ));
        }
        let warehouse_id = bill
            .warehouse_id
            .ok_or_else(|| AppError::validation("盘点单缺少仓库"))?;
        let expected_version = bill_version(bill.version)?;
        let mut changes = Vec::new();
        for line in &mut bill.details {
            let current = sqlx::query_as::<_, (Decimal, Option<NaiveDate>)>(
                "SELECT COALESCE((SELECT qty FROM stocks WHERE tenant_id=$1 \
                  AND warehouse_id=$2 AND sku_id=$3 AND batch_no=$4),0), \
                 (SELECT expire_date FROM stocks WHERE tenant_id=$1 \
                  AND warehouse_id=$2 AND sku_id=$3 AND batch_no=$4)",
            )
            .bind(tenant_id.as_uuid())
            .bind(warehouse_id.as_uuid())
            .bind(line.sku_id.as_uuid())
            .bind(&line.batch_no)
            .fetch_one(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            let previous = line.quantity;
            let current_qty = Qty4::from_decimal(current.0)?;
            if previous != current_qty || line.expire_date != current.1 {
                changes.push(jxc_application::RecountLine {
                    detail_id: line.id,
                    line_no: line.line_no,
                    previous_quantity: previous,
                    current_quantity: current_qty,
                    expire_date: current.1,
                });
            }
            line.quantity = current_qty;
            line.expire_date = current.1;
            sqlx::query(
                "UPDATE stock_bill_details SET qty=$3,expire_date=$4 WHERE tenant_id=$1 AND id=$2",
            )
            .bind(tenant_id.as_uuid())
            .bind(line.id.as_uuid())
            .bind(current_qty.to_decimal())
            .bind(current.1)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        bill.updated_at = Utc::now();
        let updated = sqlx::query(
            "UPDATE stock_bills SET version=version+1,updated_at=$3 \
             WHERE tenant_id=$1 AND id=$2 AND version=$4",
        )
        .bind(tenant_id.as_uuid())
        .bind(bill_id.as_uuid())
        .bind(bill.updated_at)
        .bind(expected_version)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if updated.rows_affected() != 1 {
            return Err(AppError::conflict("盘点单已被其他操作修改，请重试"));
        }
        bill.version += 1;
        tx.commit().await.map_err(InfraError::from)?;
        Ok((bill, changes))
    }

    async fn count_policy(
        &self,
        tenant_id: TenantId,
    ) -> Result<jxc_application::CountPolicy, AppError> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT setting_key,value_json #>> '{}' FROM system_settings \
             WHERE tenant_id=$1 AND setting_key IN \
             ('inventory.check.freeze_mode','inventory.check.gain_cost_method')",
        )
        .bind(tenant_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let mut policy = jxc_application::CountPolicy {
            freeze_mode: CountFreezeMode::default(),
            gain_cost_method: CheckGainCostMethod::default(),
        };
        for (key, text) in rows {
            match key.as_str() {
                CHECK_FREEZE_MODE_SETTING_KEY => {
                    policy.freeze_mode = CountFreezeMode::parse(&text)
                        .ok_or_else(|| AppError::infrastructure("盘点冻结策略无效"))?;
                }
                CHECK_GAIN_COST_METHOD_SETTING_KEY => {
                    policy.gain_cost_method = CheckGainCostMethod::parse(&text)
                        .ok_or_else(|| AppError::infrastructure("盘盈成本策略无效"))?;
                }
                _ => {}
            }
        }
        Ok(policy)
    }
}

async fn stage_qty(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    detail_id: StockBillDetailId,
    stage: &str,
) -> Result<Qty4, AppError> {
    let raw: Decimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(qty),0) FROM stock_bill_executions \
         WHERE tenant_id=$1 AND bill_detail_id=$2 AND stage=$3 \
           AND reversed=FALSE AND reversal_key IS NULL",
    )
    .bind(tenant_id.as_uuid())
    .bind(detail_id.as_uuid())
    .bind(stage)
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Qty4::from_decimal(raw).map_err(AppError::from)
}

#[derive(Debug, FromRow)]
struct BillListRow {
    #[sqlx(flatten)]
    header: BillRow,
    detail_count: i64,
    total_amount: Decimal,
    total_cost_amount: Decimal,
}

fn push_filters(
    query: &mut QueryBuilder<Postgres>,
    tenant_id: TenantId,
    readable_warehouse_ids: &BTreeSet<WarehouseId>,
    filter: &StockBillFilter,
) {
    query.push("b.tenant_id=").push_bind(tenant_id.as_uuid());
    query.push(" AND (b.warehouse_id IS NULL OR b.warehouse_id IN (");
    let mut separated = query.separated(", ");
    for id in readable_warehouse_ids {
        separated.push_bind(id.as_uuid());
    }
    separated.push_unseparated("))");
    query.push(" AND (b.target_warehouse_id IS NULL OR b.target_warehouse_id IN (");
    let mut separated = query.separated(", ");
    for id in readable_warehouse_ids {
        separated.push_bind(id.as_uuid());
    }
    separated.push_unseparated("))");
    query.push(" AND (b.transit_warehouse_id IS NULL OR b.transit_warehouse_id IN (");
    let mut separated = query.separated(", ");
    for id in readable_warehouse_ids {
        separated.push_bind(id.as_uuid());
    }
    separated.push_unseparated("))");
    if let Some(bill_type) = filter.bill_type {
        if bill_type == StockBillType::CostAdjust {
            query.push(" AND b.is_cost_adjust=TRUE");
        } else {
            query
                .push(" AND b.bill_type=")
                .push_bind(bill_type.as_str())
                .push(" AND b.is_cost_adjust=FALSE");
        }
    }
    if let Some(status) = filter.status {
        query.push(" AND b.status=").push_bind(status.as_str());
    }
    if let Some(warehouse_id) = filter.warehouse_id {
        query
            .push(" AND (b.warehouse_id=")
            .push_bind(warehouse_id.as_uuid())
            .push(" OR b.target_warehouse_id=")
            .push_bind(warehouse_id.as_uuid())
            .push(")");
    }
    if let Some(sku_id) = filter.sku_id {
        query
            .push(" AND EXISTS (SELECT 1 FROM stock_bill_details fd WHERE fd.tenant_id=b.tenant_id AND fd.bill_id=b.id AND fd.sku_id=")
            .push_bind(sku_id.as_uuid())
            .push(")");
    }
    if let Some(order_id) = filter.legacy_order_id {
        query.push(" AND b.legacy_order_id=").push_bind(order_id);
    }
    if let Some(source_doc_no) = &filter.source_doc_no {
        query
            .push(" AND b.source_doc_no=")
            .push_bind(source_doc_no.clone());
    }
    if let Some(from) = filter.date_from {
        query.push(" AND b.bill_date>=").push_bind(from);
    }
    if let Some(to) = filter.date_to {
        query.push(" AND b.bill_date<").push_bind(to);
    }
}

fn bill_version(version: i64) -> Result<i32, AppError> {
    i32::try_from(version).map_err(|_| AppError::validation("单据版本超出 PostgreSQL INTEGER 范围"))
}

async fn execute_special(
    tx: &mut PgConnection,
    bill: &mut StockBill,
    command: &ExecuteStockBill,
    expected_version: i32,
) -> Result<StockBill, AppError> {
    bill.validate_operation_requirements()?;
    if let Some(employee_id) = bill.responsible_employee_id {
        let exists = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM employees WHERE tenant_id=$1 AND id=$2",
        )
        .bind(bill.tenant_id.as_uuid())
        .bind(employee_id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if exists != 1 {
            return Err(AppError::validation("责任人不属于当前租户"));
        }
    }
    let requested: HashMap<StockBillDetailId, Qty4> = if command.lines.is_empty() {
        bill.details
            .iter()
            .map(|line| (line.id, line.quantity))
            .collect()
    } else {
        command
            .lines
            .iter()
            .map(|line| (line.detail_id, line.quantity))
            .collect()
    };
    if requested.is_empty() {
        return Err(AppError::validation("单据没有可执行明细"));
    }

    let source_warehouse = bill
        .warehouse_id
        .ok_or_else(|| AppError::validation("单据缺少源仓库"))?;
    let target_warehouse = bill.target_warehouse_id;
    let transit_warehouse = bill.transit_warehouse_id;
    let bill_type = bill.bill_type;
    let bill_id = bill.id;
    let tenant_id = bill.tenant_id;
    let source_bill_id = bill.source_bill_id;
    let occurred_at = bill.updated_at;
    let in_transit = bill_type == StockBillType::Transfer && transit_warehouse.is_some();
    let ship_stage = if in_transit { "ship" } else { "execute" };
    let gain_cost_method = if bill_type == StockBillType::Check {
        check_gain_cost_method(tx, tenant_id).await?
    } else {
        CheckGainCostMethod::Average
    };
    let mut executed_any = false;

    for line in &mut bill.details {
        let Some(&input_qty) = requested.get(&line.id) else {
            continue;
        };
        if execution_exists(tx, tenant_id, &command.idempotency_key, line.id).await? {
            continue;
        }
        let mut qty = input_qty;
        let direction = match bill_type {
            StockBillType::Transfer => LedgerDirection::Out,
            StockBillType::Damage => line
                .post_direction
                .and_then(|direction| match direction {
                    BillDirection::In => Some(LedgerDirection::In),
                    BillDirection::Out => Some(LedgerDirection::Out),
                    BillDirection::Adjust => Some(LedgerDirection::Adjust),
                    BillDirection::Mixed => None,
                })
                .ok_or_else(|| AppError::validation("报损明细方向无效"))?,
            StockBillType::Check => {
                let current_qty = sqlx::query_scalar::<_, Decimal>(
                    "SELECT COALESCE((SELECT qty FROM stocks WHERE tenant_id=$1 \
                      AND warehouse_id=$2 AND sku_id=$3 AND batch_no=$4),0)",
                )
                .bind(tenant_id.as_uuid())
                .bind(source_warehouse.as_uuid())
                .bind(line.sku_id.as_uuid())
                .bind(&line.batch_no)
                .fetch_one(&mut *tx)
                .await
                .map_err(InfraError::from)?;
                let current_qty = Qty4::from_decimal(current_qty)?;
                if current_qty != line.quantity {
                    return Err(AppError::conflict(format!(
                        "盘点行 {} 的账面数量在快照后已变化，请重新生成盘点单",
                        line.line_no
                    )));
                }
                if input_qty.is_negative() {
                    return Err(AppError::validation("实盘数量不能为负数"));
                }
                line.counted_quantity = Some(input_qty);
                let diff = input_qty.raw() - line.quantity.raw();
                qty = Qty4::from_raw(diff.abs());
                if diff > 0 {
                    LedgerDirection::In
                } else {
                    LedgerDirection::Out
                }
            }
            StockBillType::ReturnIn => LedgerDirection::In,
            StockBillType::ReturnOut => LedgerDirection::Out,
            _ => unreachable!(),
        };

        if matches!(
            bill_type,
            StockBillType::Transfer | StockBillType::ReturnIn | StockBillType::ReturnOut
        ) && (input_qty.raw() <= 0 || input_qty > line.remaining_quantity()?)
        {
            return Err(AppError::validation(format!(
                "单据行 {} 的执行数量超过剩余数量",
                line.line_no
            )));
        }
        if matches!(
            bill_type,
            StockBillType::ReturnIn | StockBillType::ReturnOut
        ) {
            validate_return_quantity(tx, tenant_id, bill_id, source_bill_id, line, input_qty)
                .await?;
        }

        let unit_cost = if matches!(
            bill_type,
            StockBillType::ReturnIn | StockBillType::ReturnOut
        ) {
            return_source_cost(tx, tenant_id, bill_type, line).await?
        } else if direction == LedgerDirection::In {
            if bill_type == StockBillType::Check {
                check_gain_unit_cost(tx, tenant_id, source_warehouse, line, gain_cost_method)
                    .await?
            } else {
                line.unit_price.unwrap_or(Price6::ZERO)
            }
        } else {
            Price6::ZERO
        };
        if qty.raw() > 0 {
            let out_entry = special_entry(
                tenant_id,
                bill_id,
                bill_type,
                occurred_at,
                line,
                &command.idempotency_key,
                source_warehouse,
                direction,
                qty,
                unit_cost,
                ship_stage,
                command.release_expired,
            );
            let posted = post_bill_entry(&mut *tx, &out_entry, bill_id, line.id).await?;
            line.cost_amount = Some(
                line.cost_amount
                    .unwrap_or(Money4::ZERO)
                    .checked_add(posted.cost_amount)?,
            );

            if bill_type == StockBillType::Transfer {
                let destination = if in_transit {
                    transit_warehouse
                } else {
                    target_warehouse
                };
                let target =
                    destination.ok_or_else(|| AppError::validation("调拨单缺少目标仓库"))?;
                let in_entry = special_entry(
                    tenant_id,
                    bill_id,
                    bill_type,
                    occurred_at,
                    line,
                    &command.idempotency_key,
                    target,
                    LedgerDirection::In,
                    qty,
                    posted.cost_unit_price,
                    ship_stage,
                    command.release_expired,
                );
                let _received = post_bill_entry(&mut *tx, &in_entry, bill_id, line.id).await?;
                // Source transfer cost is recorded once on the bill detail;
                // target receipt cost remains in stock_cost_flows.
            }
        }

        line.record_execution(if bill_type == StockBillType::Check {
            line.quantity
        } else {
            input_qty
        })?;
        if line.executed_quantity.raw() > 0 {
            line.cost_price = Some(Price6::from_amount_and_qty(
                line.cost_amount.unwrap_or(Money4::ZERO),
                line.executed_quantity,
            )?);
        }
        let updated = sqlx::query(
            "UPDATE stock_bill_details SET executed_qty=$3,counted_qty=$4,cost_price=$5,cost_amount=$6 \
             WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(line.id.as_uuid())
        .bind(line.executed_quantity.to_decimal())
        .bind(line.counted_quantity.map(Qty4::to_decimal))
        .bind(line.cost_price.map(Price6::to_decimal))
        .bind(line.cost_amount.map(Money4::to_decimal))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if updated.rows_affected() != 1 {
            return Err(AppError::conflict("库存单据明细更新失败"));
        }

        let execution_direction = if bill_type == StockBillType::Transfer {
            LedgerDirection::Out
        } else {
            direction
        };
        sqlx::query(
            "INSERT INTO stock_bill_executions \
             (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount,idempotency_key,executed_at,stage) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
        )
        .bind(StockFlowId::new().as_uuid())
        .bind(tenant_id.as_uuid())
        .bind(bill_id.as_uuid())
        .bind(line.id.as_uuid())
        .bind(execution_direction.as_str())
        .bind(qty.to_decimal())
        .bind(line.cost_amount.unwrap_or(Money4::ZERO).to_decimal())
        .bind(&command.idempotency_key)
        .bind(occurred_at)
        .bind(ship_stage)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        executed_any = true;
    }
    if !executed_any {
        return Ok(bill.clone());
    }

    bill.status = if in_transit {
        StockBillStatus::Executing
    } else if bill.all_lines_executed() {
        StockBillStatus::Closed
    } else {
        StockBillStatus::Executing
    };
    bill.version += 1;
    bill.updated_at = Utc::now();
    let updated = sqlx::query(
        "UPDATE stock_bills SET status=$3,version=version+1,updated_at=$4 \
         WHERE tenant_id=$1 AND id=$2 AND version=$5",
    )
    .bind(tenant_id.as_uuid())
    .bind(bill_id.as_uuid())
    .bind(bill.status.as_str())
    .bind(bill.updated_at)
    .bind(expected_version)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if updated.rows_affected() != 1 {
        return Err(AppError::conflict("单据已被其他操作修改，请重新加载"));
    }
    Ok(bill.clone())
}

async fn check_gain_cost_method(
    tx: &mut PgConnection,
    tenant_id: TenantId,
) -> Result<CheckGainCostMethod, AppError> {
    let raw: Option<String> = sqlx::query_scalar(
        "SELECT value_json #>> '{}' FROM system_settings \
         WHERE tenant_id=$1 AND setting_key='inventory.check.gain_cost_method'",
    )
    .bind(tenant_id.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let Some(raw) = raw else {
        return Ok(CheckGainCostMethod::default());
    };
    CheckGainCostMethod::parse(&raw).ok_or_else(|| AppError::infrastructure("盘盈成本策略无效"))
}

async fn check_gain_unit_cost(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    warehouse_id: WarehouseId,
    line: &StockBillDetail,
    method: CheckGainCostMethod,
) -> Result<Price6, AppError> {
    match method {
        CheckGainCostMethod::Specified => line.unit_price.ok_or_else(|| {
            AppError::validation("盘盈成本策略为 specified 时必须在盘点明细填写单价")
        }),
        CheckGainCostMethod::Average => {
            let row: Option<(Decimal, Decimal)> = sqlx::query_as(
                "SELECT qty,avg_cost FROM stocks WHERE tenant_id=$1 \
                 AND warehouse_id=$2 AND sku_id=$3 AND batch_no=$4",
            )
            .bind(tenant_id.as_uuid())
            .bind(warehouse_id.as_uuid())
            .bind(line.sku_id.as_uuid())
            .bind(&line.batch_no)
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            match row {
                Some((qty, avg_cost)) if qty > Decimal::ZERO => Ok(Price6::from_decimal(avg_cost)?),
                _ => Err(AppError::validation(
                    "盘盈批次没有正库存均价，无法按 average 确定成本；请改用 last_receipt 或 specified",
                )),
            }
        }
        CheckGainCostMethod::LastReceipt => {
            let cost: Option<Decimal> = sqlx::query_scalar(
                "SELECT f.unit_cost FROM stock_cost_flows f \
                 JOIN stock_bills b ON b.tenant_id=f.tenant_id AND b.id=f.bill_id \
                 WHERE f.tenant_id=$1 AND f.warehouse_id=$2 AND f.sku_id=$3 \
                   AND f.batch_no=$4 AND f.direction='in' AND f.reversed=FALSE \
                   AND b.bill_type<>'check' \
                 ORDER BY f.occurred_at DESC,f.id DESC LIMIT 1",
            )
            .bind(tenant_id.as_uuid())
            .bind(warehouse_id.as_uuid())
            .bind(line.sku_id.as_uuid())
            .bind(&line.batch_no)
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            cost.map(Price6::from_decimal).transpose()?.ok_or_else(|| {
                AppError::validation(
                    "盘盈批次没有历史入库成本，无法按 last_receipt 计价；请改用 specified",
                )
            })
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn special_entry(
    tenant_id: TenantId,
    bill_id: StockBillId,
    bill_type: StockBillType,
    occurred_at: DateTime<Utc>,
    line: &StockBillDetail,
    command_key: &str,
    warehouse_id: WarehouseId,
    direction: LedgerDirection,
    quantity: Qty4,
    unit_cost: Price6,
    stage: &str,
    release_expired: bool,
) -> LedgerEntry {
    LedgerEntry {
        tenant_id,
        warehouse_id,
        sku_id: line.sku_id,
        batch_no: line.batch_no.clone(),
        expire_date: line.expire_date,
        direction,
        movement_type: stage_movement(stage, bill_type),
        quantity,
        unit_cost,
        cost_override: (bill_type == StockBillType::ReturnOut && direction == LedgerDirection::Out)
            .then_some(unit_cost),
        cost_layer_id: None,
        allow_negative_stock: false,
        expired_release: release_expired,
        released_reserved_quantity: Qty4::ZERO,
        reference_type: "stock_bill".into(),
        reference_id: bill_id.to_string(),
        bill_id: Some(bill_id),
        bill_detail_id: Some(line.id),
        source_line_key: format!(
            "{}:{}:{}:{}",
            line.id,
            command_key,
            stage,
            direction.as_str()
        ),
        request_key: command_key.into(),
        occurred_at,
    }
}

/// Movement type recorded for each execution stage. In-transit ship/receive
/// keep the bill type; the write-off of an unreceived difference is explicit.
fn stage_movement(stage: &str, bill_type: StockBillType) -> String {
    match stage {
        "shortage" => "transfer_shortage".into(),
        _ => bill_type.as_str().into(),
    }
}

async fn validate_return_quantity(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
    source_bill_id: Option<StockBillId>,
    line: &StockBillDetail,
    quantity: Qty4,
) -> Result<(), AppError> {
    let source_bill_id = source_bill_id.ok_or_else(|| AppError::validation("退货单缺少来源单"))?;
    let source_detail_id = line
        .source_detail_id
        .as_deref()
        .ok_or_else(|| AppError::validation("退货明细缺少来源明细"))?;
    let source_detail_uuid = Uuid::parse_str(source_detail_id)
        .map_err(|_| AppError::validation("退货来源明细 UUID 无效"))?;
    let source = load_bill(tx, tenant_id, source_bill_id)
        .await?
        .ok_or_else(|| AppError::not_found("库存单据不存在"))?;
    let source_detail = source
        .details
        .iter()
        .find(|detail| detail.id.as_uuid() == source_detail_uuid)
        .ok_or_else(|| AppError::validation("来源明细不属于来源单"))?;
    if source_detail.sku_id != line.sku_id {
        return Err(AppError::validation("退货 SKU 与来源明细不一致"));
    }
    let already_returned = sqlx::query_scalar::<_, Decimal>(
        "SELECT COALESCE(SUM(e.qty),0) FROM stock_bill_executions e \
         JOIN stock_bill_details d ON d.tenant_id=e.tenant_id AND d.id=e.bill_detail_id \
         WHERE e.tenant_id=$1 AND d.source_detail_id=$2 AND e.bill_id<>$3 \
           AND e.reversed=FALSE AND e.reversal_key IS NULL",
    )
    .bind(tenant_id.as_uuid())
    .bind(source_detail_uuid)
    .bind(bill_id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let returned = Qty4::from_decimal(already_returned)?;
    let remaining = source_detail
        .executed_quantity
        .checked_sub(returned)
        .map_err(AppError::from)?;
    if quantity > remaining {
        return Err(AppError::validation(format!(
            "退货数量超过来源明细可退数量 {remaining}"
        )));
    }
    Ok(())
}

async fn return_source_cost(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill_type: StockBillType,
    line: &StockBillDetail,
) -> Result<Price6, AppError> {
    let source_detail_id = line
        .source_detail_id
        .as_deref()
        .ok_or_else(|| AppError::validation("退货明细缺少来源明细"))?;
    let source_detail_id = Uuid::parse_str(source_detail_id)
        .map_err(|_| AppError::validation("退货来源明细 UUID 无效"))?;
    let row = sqlx::query_as::<_, (String, Decimal, Decimal)>(
        "SELECT direction,SUM(cost_amount) AS cost_amount,SUM(qty) AS qty \
         FROM stock_bill_executions \
         WHERE tenant_id=$1 AND bill_detail_id=$2 \
           AND reversed=FALSE AND reversal_key IS NULL GROUP BY direction",
    )
    .bind(tenant_id.as_uuid())
    .bind(source_detail_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?
    .ok_or_else(|| AppError::validation("来源明细尚无已执行成本，不能退货"))?;
    let (direction, cost_amount, qty) = row;
    let expected = match bill_type {
        StockBillType::ReturnIn => "out",
        StockBillType::ReturnOut => "in",
        _ => unreachable!(),
    };
    if direction != expected {
        return Err(AppError::validation("退货类型与来源单方向不一致"));
    }
    let amount = Money4::from_decimal(cost_amount)?;
    let qty = Qty4::from_decimal(qty)?;
    Price6::from_amount_and_qty(amount, qty).map_err(AppError::from)
}

async fn reserve_bill_key(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    key: &str,
    operation: &str,
    bill_id: &str,
) -> Result<bool, AppError> {
    let inserted = sqlx::query(
        "INSERT INTO idempotency_records \
         (id,tenant_id,idempotency_key,operation,reference_type,reference_id) \
         VALUES ($1,$2,$3,$4,'stock_bill',$5) \
         ON CONFLICT (tenant_id,idempotency_key) DO NOTHING RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id.as_uuid())
    .bind(key)
    .bind(operation)
    .bind(bill_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?
    .is_some();
    Ok(inserted)
}

async fn find_idempotent_bill(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    key: &str,
    expected_operation: &str,
    expected_reference: Option<StockBillId>,
) -> Result<Option<StockBill>, AppError> {
    let record = sqlx::query_as::<_, (String, String, String)>(
        "SELECT operation,reference_type,reference_id FROM idempotency_records \
         WHERE tenant_id=$1 AND idempotency_key=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let Some((operation, reference_type, reference_id)) = record else {
        return Ok(None);
    };
    if operation != expected_operation || reference_type != "stock_bill" {
        return Err(AppError::conflict("幂等键已用于其他操作"));
    }
    let bill_id = reference_id
        .parse::<Uuid>()
        .map_err(|_| AppError::conflict("幂等记录的单据引用无效"))?
        .into();
    if let Some(expected) = expected_reference
        && bill_id != expected
    {
        return Err(AppError::conflict("幂等键已用于其他单据"));
    }
    load_bill(tx, tenant_id, bill_id)
        .await?
        .map(Some)
        .ok_or_else(|| AppError::conflict("幂等记录指向的单据不存在"))
}

async fn insert_detail(
    tx: &mut PgConnection,
    bill: &StockBill,
    line: &StockBillDetail,
) -> Result<(), AppError> {
    let source_detail_id = line
        .source_detail_id
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|error| InfraError::message(format!("无效来源明细 UUID: {error}")))?;
    sqlx::query(
        "INSERT INTO stock_bill_details \
         (id,tenant_id,bill_id,line_no,sku_id,batch_no,expire_date,qty,executed_qty, \
          unit_price,amount,cost_price,cost_amount,source_detail_id,remark, \
          post_direction,counted_qty) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)",
    )
    .bind(line.id.as_uuid())
    .bind(line.tenant_id.as_uuid())
    .bind(bill.id.as_uuid())
    .bind(line.line_no)
    .bind(line.sku_id.as_uuid())
    .bind(&line.batch_no)
    .bind(line.expire_date)
    .bind(line.quantity.to_decimal())
    .bind(line.executed_quantity.to_decimal())
    .bind(line.unit_price.map(Price6::to_decimal))
    .bind(line.amount.map(Money4::to_decimal))
    .bind(line.cost_price.map(Price6::to_decimal))
    .bind(line.cost_amount.map(Money4::to_decimal))
    .bind(source_detail_id)
    .bind(&line.remark)
    .bind(line.post_direction.map(|direction| direction.as_str()))
    .bind(line.counted_quantity.map(Qty4::to_decimal))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

async fn load_bill(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
) -> Result<Option<StockBill>, AppError> {
    let row =
        sqlx::query_as::<_, BillRow>("SELECT * FROM stock_bills WHERE tenant_id=$1 AND id=$2")
            .bind(tenant_id.as_uuid())
            .bind(bill_id.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let details = load_details(tx, tenant_id, bill_id, false).await?;
    map_bill(row, details).map(Some)
}

pub(crate) async fn load_details(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
    for_update: bool,
) -> Result<Vec<StockBillDetail>, InfraError> {
    let sql = if for_update {
        "SELECT * FROM stock_bill_details WHERE tenant_id=$1 AND bill_id=$2 \
         ORDER BY line_no FOR UPDATE"
    } else {
        "SELECT * FROM stock_bill_details WHERE tenant_id=$1 AND bill_id=$2 ORDER BY line_no"
    };
    let rows = sqlx::query_as::<_, DetailRow>(sql)
        .bind(tenant_id.as_uuid())
        .bind(bill_id.as_uuid())
        .fetch_all(&mut *tx)
        .await?;
    rows.into_iter().map(map_detail).collect()
}

fn stored_bill_type(bill_type: StockBillType) -> &'static str {
    if bill_type == StockBillType::CostAdjust {
        StockBillType::OtherIn.as_str()
    } else {
        bill_type.as_str()
    }
}

pub(crate) fn map_bill(row: BillRow, details: Vec<StockBillDetail>) -> Result<StockBill, AppError> {
    let status = match row.status.as_str() {
        "draft" => StockBillStatus::Draft,
        "submitted" => StockBillStatus::Submitted,
        "approved" => StockBillStatus::Approved,
        "executing" => StockBillStatus::Executing,
        "closed" => StockBillStatus::Closed,
        "void" => StockBillStatus::Void,
        other => return Err(DomainError::infrastructure(format!("未知单据状态 {other}")).into()),
    };
    Ok(StockBill {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        bill_type: if row.is_cost_adjust {
            StockBillType::CostAdjust
        } else {
            StockBillType::parse(&row.bill_type)?
        },
        bill_no: row.bill_no,
        bill_date: row.bill_date,
        partner_id: row.partner_id.map(Into::into),
        warehouse_id: row.warehouse_id.map(Into::into),
        target_warehouse_id: row.target_warehouse_id.map(Into::into),
        transit_warehouse_id: row.transit_warehouse_id.map(Into::into),
        status,
        source_bill_id: row.source_bill_id.map(Into::into),
        legacy_order_id: row.legacy_order_id,
        source_doc_no: row.source_doc_no,
        remark: row.remark,
        reason: row.reason,
        responsible_employee_id: row.responsible_employee_id.map(Into::into),
        version: i64::from(row.version),
        created_at: row.created_at,
        updated_at: row.updated_at,
        details,
    })
}

fn map_detail(row: DetailRow) -> Result<StockBillDetail, InfraError> {
    Ok(StockBillDetail {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        bill_id: row.bill_id.into(),
        line_no: row.line_no,
        sku_id: row.sku_id.into(),
        batch_no: row.batch_no,
        expire_date: row.expire_date,
        quantity: Qty4::from_decimal(row.qty)?,
        executed_quantity: Qty4::from_decimal(row.executed_qty)?,
        counted_quantity: row.counted_qty.map(Qty4::from_decimal).transpose()?,
        post_direction: row.post_direction.as_deref().and_then(BillDirection::parse),
        unit_price: row.unit_price.map(Price6::from_decimal).transpose()?,
        amount: row.amount.map(Money4::from_decimal).transpose()?,
        cost_price: row.cost_price.map(Price6::from_decimal).transpose()?,
        cost_amount: row.cost_amount.map(Money4::from_decimal).transpose()?,
        source_detail_id: row.source_detail_id.map(|id| id.to_string()),
        remark: row.remark,
    })
}

async fn execution_exists(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    idempotency_key: &str,
    detail_id: StockBillDetailId,
) -> Result<bool, AppError> {
    let row = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM stock_bill_executions \
         WHERE tenant_id=$1 AND idempotency_key=$2 AND bill_detail_id=$3",
    )
    .bind(tenant_id.as_uuid())
    .bind(idempotency_key)
    .bind(detail_id.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(row.is_some())
}

async fn execution_exists_for_bill(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
    idempotency_key: &str,
) -> Result<bool, AppError> {
    let row = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM stock_bill_executions \
         WHERE tenant_id=$1 AND bill_id=$2 AND idempotency_key=$3 LIMIT 1",
    )
    .bind(tenant_id.as_uuid())
    .bind(bill_id.as_uuid())
    .bind(idempotency_key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(row.is_some())
}

/// Check whether the bill's business month already has a closed accounting
/// period. Returns the period string if closed, `Ok(None)` otherwise.
pub(crate) async fn closed_period_for_bill(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
) -> Result<Option<String>, AppError> {
    let period = {
        let bill_date: DateTime<Utc> =
            sqlx::query_scalar("SELECT bill_date FROM stock_bills WHERE tenant_id=$1 AND id=$2")
                .bind(tenant_id.as_uuid())
                .bind(bill_id.as_uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
                .ok_or_else(|| AppError::not_found("库存单据不存在"))?;
        bill_date.format("%Y-%m").to_string()
    };
    crate::accounting_period_pg::lock_period_for_check(tx, tenant_id, &period).await?;
    let period: Option<String> = sqlx::query_scalar(
        "SELECT ap.period \
         FROM stock_bills sb \
         JOIN accounting_periods ap \
           ON ap.tenant_id = sb.tenant_id \
          AND ap.period = to_char(sb.bill_date AT TIME ZONE 'UTC', 'YYYY-MM') \
         WHERE sb.tenant_id = $1 AND sb.id = $2 AND ap.status = 'closed'",
    )
    .bind(tenant_id.as_uuid())
    .bind(bill_id.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(period)
}

async fn closed_period_for_date(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    date: DateTime<Utc>,
) -> Result<Option<String>, AppError> {
    let period = date.format("%Y-%m").to_string();
    crate::accounting_period_pg::lock_period_for_check(tx, tenant_id, &period).await?;
    let closed: Option<String> = sqlx::query_scalar(
        "SELECT period FROM accounting_periods \
         WHERE tenant_id=$1 AND period=$2 AND status='closed'",
    )
    .bind(tenant_id.as_uuid())
    .bind(&period)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(closed)
}

fn closed_period_error(period: &str) -> AppError {
    AppError::conflict(format!(
        "会计期间 {period} 已结账，禁止新增或修改单据，请反结账后重试或联系管理员"
    ))
}

async fn post_bill_entry(
    tx: &mut PgConnection,
    entry: &LedgerEntry,
    bill_id: StockBillId,
    bill_detail_id: StockBillDetailId,
) -> Result<LedgerResult, AppError> {
    validate_entry(entry)?;

    let goods_flags = sqlx::query_as::<_, (bool, bool)>(
        "SELECT g.track_inventory,g.is_service FROM skus s \
         JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id \
         WHERE s.tenant_id=$1 AND s.id=$2",
    )
    .bind(entry.tenant_id.as_uuid())
    .bind(entry.sku_id.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?
    .ok_or_else(|| AppError::from(DomainError::not_found("SKU 不存在")))?;
    let (track_inventory, is_service) = goods_flags;
    if !track_inventory || is_service {
        return Err(AppError::from(DomainError::validation(
            "服务类或不跟踪库存的商品不能记账",
        )));
    }

    // Keep the bill-specific PG posting path aligned with the shared ledger:
    // an open count freezes its snapshot row for all other source bills.
    let frozen: Option<Uuid> = sqlx::query_scalar(
        "SELECT b.id FROM stock_bills b \
         JOIN stock_bill_details d ON d.tenant_id=b.tenant_id AND d.bill_id=b.id \
         WHERE b.tenant_id=$1 AND b.bill_type='check' \
           AND b.status IN ('submitted','approved','executing') \
           AND b.warehouse_id=$2 AND d.sku_id=$3 AND d.batch_no=$4 \
           AND COALESCE((SELECT s.value_json #>> '{}' FROM system_settings s \
             WHERE s.tenant_id=$1 AND s.setting_key='inventory.check.freeze_mode'),'strict')='strict' \
           AND ($5 IS NULL OR b.id<>$5) LIMIT 1",
    )
    .bind(entry.tenant_id.as_uuid())
    .bind(entry.warehouse_id.as_uuid())
    .bind(entry.sku_id.as_uuid())
    .bind(&entry.batch_no)
    .bind(entry.bill_id.map(|id| id.as_uuid()))
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if frozen.is_some() {
        return Err(AppError::conflict(
            "该库存行被未完结的盘点单冻结，请先完成或作废盘点",
        ));
    }

    sqlx::query(
        "INSERT INTO stocks \
         (id,tenant_id,warehouse_id,sku_id,batch_no,expire_date,qty,reserved_qty, \
          avg_cost,total_amount,version,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,$5,$6,0,0,0,0,0,$7,$7) \
         ON CONFLICT (tenant_id,warehouse_id,sku_id,batch_no) DO NOTHING",
    )
    .bind(StockId::new().as_uuid())
    .bind(entry.tenant_id.as_uuid())
    .bind(entry.warehouse_id.as_uuid())
    .bind(entry.sku_id.as_uuid())
    .bind(&entry.batch_no)
    .bind(entry.expire_date)
    .bind(entry.occurred_at)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    let stock = lock_stock(tx, entry).await?;
    if let Some(replayed) = find_replay(tx, entry).await? {
        return Ok(replayed);
    }

    let balance = CostBalance {
        quantity: stock.quantity,
        total_amount: stock.total_amount,
        avg_cost: stock.avg_cost,
        version: i64::from(stock.version),
    };
    let (next, movement) = match entry.direction {
        LedgerDirection::In => {
            MovingAverageCosting::receive(balance, entry.quantity, entry.unit_cost)
        }
        LedgerDirection::Out => {
            if !entry.expired_release
                && stock
                    .expire_date
                    .is_some_and(|date| date < entry.occurred_at.date_naive())
            {
                return Err(AppError::validation(format!(
                    "批次 {} 已于 {} 过期，需授权放行后才能出库",
                    if entry.batch_no.is_empty() {
                        "无批次".to_string()
                    } else {
                        entry.batch_no.clone()
                    },
                    stock.expire_date.expect("checked above")
                )));
            }
            let available = stock
                .quantity
                .checked_sub(stock.reserved)
                .map_err(AppError::from)?;
            if available.raw() < entry.quantity.raw() && !entry.allow_negative_stock {
                return Err(AppError::from(DomainError::InsufficientStock {
                    available: available.to_string(),
                    requested: entry.quantity.to_string(),
                }));
            }
            if let Some(source_cost) = entry.cost_override {
                MovingAverageCosting::issue_at_source_cost(balance, entry.quantity, source_cost)
            } else {
                MovingAverageCosting::issue(
                    balance,
                    entry.quantity,
                    entry.allow_negative_stock,
                    Some(entry.unit_cost),
                )
            }
        }
        LedgerDirection::Adjust => {
            if stock.quantity.raw() <= 0 {
                return Err(AppError::validation("零库存或负库存批次不能进行成本调整"));
            }
            let new_cost = entry.unit_cost;
            new_cost.require_non_negative()?;
            let new_total = Money4::from_qty_and_price(stock.quantity, new_cost)?;
            let next_balance = CostBalance::new(stock.quantity, new_total, new_cost);
            let delta = new_total.checked_sub(stock.total_amount)?;
            let mv = jxc_domain::costing::CostMovement {
                quantity: Qty4::ZERO,
                unit_cost: new_cost,
                amount: delta,
                estimated: false,
            };
            Ok((next_balance, mv))
        }
    }
    .map_err(AppError::from)?;

    let updated = sqlx::query(
        "UPDATE stocks SET qty=$5,avg_cost=$6,total_amount=$7,version=version+1, \
              expire_date=COALESCE(expire_date,$8),updated_at=$9 \
         WHERE tenant_id=$1 AND id=$2 AND version=$3 AND warehouse_id=$4",
    )
    .bind(entry.tenant_id.as_uuid())
    .bind(stock.stock_id.as_uuid())
    .bind(stock.version)
    .bind(entry.warehouse_id.as_uuid())
    .bind(next.quantity.to_decimal())
    .bind(next.avg_cost.to_decimal())
    .bind(next.total_amount.to_decimal())
    .bind(entry.expire_date)
    .bind(entry.occurred_at)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if updated.rows_affected() != 1 {
        return Err(AppError::conflict("库存行已被其他事务修改，请重试"));
    }

    let flow_id = StockFlowId::new();
    sqlx::query(
        "INSERT INTO stock_flows \
         (id,tenant_id,warehouse_id,sku_id,batch_no,direction,movement_type,qty,qty_after, \
          reference_type,reference_id,source_line_key,request_key,occurred_at,created_at, \
          bill_id,bill_detail_id) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$14,$15,$16)",
    )
    .bind(flow_id.as_uuid())
    .bind(entry.tenant_id.as_uuid())
    .bind(entry.warehouse_id.as_uuid())
    .bind(entry.sku_id.as_uuid())
    .bind(&entry.batch_no)
    .bind(entry.direction.as_str())
    .bind(&entry.movement_type)
    .bind(if entry.direction == LedgerDirection::Adjust {
        Qty4::ZERO.to_decimal()
    } else {
        entry.quantity.to_decimal()
    })
    .bind(next.quantity.to_decimal())
    .bind(&entry.reference_type)
    .bind(&entry.reference_id)
    .bind(&entry.source_line_key)
    .bind(&entry.request_key)
    .bind(entry.occurred_at)
    .bind(bill_id.as_uuid())
    .bind(bill_detail_id.as_uuid())
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    let cost_flow_id = StockCostFlowId::new();
    sqlx::query(
        "INSERT INTO stock_cost_flows \
         (id,tenant_id,warehouse_id,sku_id,batch_no,direction,qty,unit_cost,amount,method, \
          is_estimated,reversed,occurred_at,created_at,bill_id,bill_detail_id,stock_flow_id) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,'moving_avg',$10,FALSE,$11,$11,$12,$13,$14)",
    )
    .bind(cost_flow_id.as_uuid())
    .bind(entry.tenant_id.as_uuid())
    .bind(entry.warehouse_id.as_uuid())
    .bind(entry.sku_id.as_uuid())
    .bind(&entry.batch_no)
    .bind(entry.direction.as_str())
    .bind(if entry.direction == LedgerDirection::Adjust {
        Qty4::ZERO.to_decimal()
    } else {
        entry.quantity.to_decimal()
    })
    .bind(movement.unit_cost.to_decimal())
    .bind(movement.amount.to_decimal())
    .bind(movement.estimated)
    .bind(entry.occurred_at)
    .bind(bill_id.as_uuid())
    .bind(bill_detail_id.as_uuid())
    .bind(flow_id.as_uuid())
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    Ok(LedgerResult {
        stock_id: stock.stock_id,
        quantity_after: next.quantity,
        amount_after: next.total_amount,
        avg_cost_after: next.avg_cost,
        cost_amount: movement.amount,
        cost_unit_price: movement.unit_cost,
        replayed: false,
        stock_flow_id: Some(flow_id),
        stock_cost_flow_id: Some(cost_flow_id),
    })
}

struct LockedStock {
    stock_id: StockId,
    quantity: Qty4,
    reserved: Qty4,
    avg_cost: Price6,
    total_amount: Money4,
    version: i32,
    expire_date: Option<NaiveDate>,
}

async fn lock_stock(tx: &mut PgConnection, entry: &LedgerEntry) -> Result<LockedStock, InfraError> {
    let row = sqlx::query_as::<_, LockedStockRow>(
        "SELECT id,qty,reserved_qty,avg_cost,total_amount,version,expire_date FROM stocks \
         WHERE tenant_id=$1 AND warehouse_id=$2 AND sku_id=$3 AND batch_no=$4 FOR UPDATE",
    )
    .bind(entry.tenant_id.as_uuid())
    .bind(entry.warehouse_id.as_uuid())
    .bind(entry.sku_id.as_uuid())
    .bind(&entry.batch_no)
    .fetch_one(&mut *tx)
    .await?;

    Ok(LockedStock {
        stock_id: row.id.into(),
        quantity: Qty4::from_decimal(row.qty)?,
        reserved: Qty4::from_decimal(row.reserved_qty)?,
        avg_cost: Price6::from_decimal(row.avg_cost)?,
        total_amount: Money4::from_decimal(row.total_amount)?,
        version: row.version,
        expire_date: row.expire_date,
    })
}

async fn find_replay(
    tx: &mut PgConnection,
    entry: &LedgerEntry,
) -> Result<Option<LedgerResult>, InfraError> {
    let row = sqlx::query_as::<_, ReplayRow>(
        "SELECT s.id AS stock_id,s.qty,s.total_amount,s.avg_cost \
         FROM stock_flows f \
         JOIN stocks s ON s.tenant_id=f.tenant_id \
           AND s.warehouse_id=f.warehouse_id AND s.sku_id=f.sku_id \
           AND s.batch_no=f.batch_no \
         WHERE f.tenant_id=$1 AND f.reference_type=$2 AND f.reference_id=$3 \
           AND f.source_line_key=$4 AND f.direction=$5",
    )
    .bind(entry.tenant_id.as_uuid())
    .bind(&entry.reference_type)
    .bind(&entry.reference_id)
    .bind(&entry.source_line_key)
    .bind(entry.direction.as_str())
    .fetch_optional(&mut *tx)
    .await?;

    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(LedgerResult {
        stock_id: row.stock_id.into(),
        quantity_after: Qty4::from_decimal(row.qty)?,
        amount_after: Money4::from_decimal(row.total_amount)?,
        avg_cost_after: Price6::from_decimal(row.avg_cost)?,
        cost_amount: Money4::ZERO,
        cost_unit_price: Price6::ZERO,
        replayed: true,
        stock_flow_id: None,
        stock_cost_flow_id: None,
    }))
}

/// PG 镜像：反向过账一个已执行单据。语义见 SQLite 同名函数。
#[allow(dead_code)]
pub(crate) async fn reverse_execute_stock_bill(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
    request_key: &str,
) -> Result<i32, AppError> {
    let reverse_key = format!("{bill_id}-reverse-{request_key}");

    let already: Option<i64> = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_bill_executions WHERE tenant_id=$1 AND bill_id=$2 AND idempotency_key=$3",
    )
    .bind(tenant_id.as_uuid())
    .bind(bill_id.as_uuid())
    .bind(&reverse_key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if already.unwrap_or(0) > 0 {
        return Ok(0);
    }

    #[derive(FromRow)]
    struct ExecRow {
        bill_detail_id: Uuid,
        direction: String,
        qty: Decimal,
        cost_amount: Decimal,
        stock_flow_id: Option<Uuid>,
        stock_cost_flow_id: Option<Uuid>,
    }
    let execs: Vec<ExecRow> = sqlx::query_as(
        "SELECT bill_detail_id, direction, qty, cost_amount, stock_flow_id, stock_cost_flow_id \
         FROM stock_bill_executions \
         WHERE tenant_id=$1 AND bill_id=$2 AND stock_flow_id IS NOT NULL \
         ORDER BY executed_at ASC",
    )
    .bind(tenant_id.as_uuid())
    .bind(bill_id.as_uuid())
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    if execs.is_empty() {
        return Err(AppError::conflict("没有可反审核的过账流水"));
    }

    let mut reversed_count = 0;

    for exec in execs {
        let orig_flow_id = match exec.stock_flow_id {
            Some(id) => id,
            None => continue,
        };
        let orig_cost_flow_id = match exec.stock_cost_flow_id {
            Some(id) => id,
            None => continue,
        };

        #[derive(FromRow)]
        struct FlowRow {
            warehouse_id: Uuid,
            sku_id: Uuid,
            batch_no: String,
            reference_type: String,
            reference_id: String,
            source_line_key: String,
        }
        let flow_row: FlowRow = sqlx::query_as(
            "SELECT warehouse_id, sku_id, batch_no, reference_type, reference_id, source_line_key \
             FROM stock_flows WHERE id=$1 AND tenant_id=$2",
        )
        .bind(orig_flow_id)
        .bind(tenant_id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        let direction = match exec.direction.as_str() {
            "in" => LedgerDirection::Out,
            "out" => LedgerDirection::In,
            other => return Err(AppError::infrastructure(format!("未知方向 {other}"))),
        };
        let quantity = Qty4::from_decimal(exec.qty)?;
        let warehouse_id = WarehouseId::from_uuid(flow_row.warehouse_id);
        let sku_id = SkuId::from_uuid(flow_row.sku_id);
        let bill_detail_id = StockBillDetailId::from_uuid(exec.bill_detail_id);

        let entry = LedgerEntry {
            tenant_id,
            warehouse_id,
            sku_id,
            batch_no: flow_row.batch_no.clone(),
            expire_date: None,
            direction,
            movement_type: "reverse_original".to_string(),
            quantity,
            unit_cost: Price6::ZERO,
            cost_override: None,
            cost_layer_id: None,
            allow_negative_stock: true,
            expired_release: false,
            released_reserved_quantity: Qty4::ZERO,
            reference_type: format!("{}_reverse", flow_row.reference_type),
            reference_id: flow_row.reference_id.clone(),
            bill_id: Some(bill_id),
            bill_detail_id: Some(bill_detail_id),
            source_line_key: format!("reverse:{}", flow_row.source_line_key),
            request_key: reverse_key.clone(),
            occurred_at: chrono::Utc::now(),
        };

        let result = crate::ledger_pg::post_in_transaction(&mut *tx, &entry).await?;

        sqlx::query(
            "UPDATE stock_flows SET reversed=TRUE, reversal_of=$1 WHERE id=$2 AND tenant_id=$3",
        )
        .bind(result.stock_flow_id.map(|id| id.as_uuid()))
        .bind(orig_flow_id)
        .bind(tenant_id.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        sqlx::query(
            "UPDATE stock_cost_flows SET reversed=TRUE, reversal_of=$1 WHERE id=$2 AND tenant_id=$3",
        )
        .bind(result.stock_cost_flow_id.map(|id| id.as_uuid()))
        .bind(orig_cost_flow_id)
        .bind(tenant_id.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        sqlx::query(
            "INSERT INTO stock_bill_executions \
             (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount, \
              idempotency_key,executed_at,stock_flow_id,stock_cost_flow_id) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
        )
        .bind(StockFlowId::new().as_uuid())
        .bind(tenant_id.as_uuid())
        .bind(bill_id.as_uuid())
        .bind(exec.bill_detail_id)
        .bind(direction.as_str())
        .bind(quantity.to_decimal())
        .bind(Money4::ZERO.to_decimal())
        .bind(&reverse_key)
        .bind(chrono::Utc::now())
        .bind(result.stock_flow_id.map(|id| id.as_uuid()))
        .bind(result.stock_cost_flow_id.map(|id| id.as_uuid()))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        reversed_count += 1;
    }

    Ok(reversed_count)
}
