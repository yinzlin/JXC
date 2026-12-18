#![cfg(feature = "sqlite")]

use std::collections::{BTreeSet, HashMap};

use async_trait::async_trait;
use sqlx::{QueryBuilder, Row, Sqlite, SqlitePool};
use uuid::Uuid;

use jxc_application::{
    AppError, ExecuteStockBill, LedgerDirection, LedgerEntry, LedgerResult, ReceiveTransitBill,
    StockBillFilter, StockBillListItem, StockBillRepository,
};
use jxc_domain::*;

use crate::{error::InfraError, sqlite::support};

pub struct SqliteStockBillRepository {
    pool: SqlitePool,
}

impl SqliteStockBillRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl StockBillRepository for SqliteStockBillRepository {
    async fn create(&self, bill: &StockBill, idempotency_key: &str) -> Result<StockBill, AppError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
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
        reserve_bill_key(
            &mut tx,
            bill.tenant_id,
            idempotency_key,
            "stock_bill.create",
            &bill.id.to_string(),
        )
        .await?;
        if let Some(closed_period) =
            closed_period_for_date(&mut tx, bill.tenant_id, bill.bill_date).await?
        {
            return Err(closed_period_error(&closed_period));
        }
        sqlx::query(
            "INSERT INTO stock_bills \
             (id,tenant_id,bill_type,bill_no,bill_date,partner_id,warehouse_id, \
              target_warehouse_id,transit_warehouse_id,status,source_bill_id,source_doc_no, \
              remark,reason,responsible_employee_id,version,created_at,updated_at,is_cost_adjust) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
        )
        .bind(bill.id.to_string())
        .bind(bill.tenant_id.to_string())
        .bind(stored_bill_type(bill.bill_type))
        .bind(&bill.bill_no)
        .bind(support::timestamp(bill.bill_date))
        .bind(bill.partner_id.map(|id| id.to_string()))
        .bind(bill.warehouse_id.map(|id| id.to_string()))
        .bind(bill.target_warehouse_id.map(|id| id.to_string()))
        .bind(bill.transit_warehouse_id.map(|id| id.to_string()))
        .bind(bill.status.as_str())
        .bind(bill.source_bill_id.map(|id| id.to_string()))
        .bind(&bill.source_doc_no)
        .bind(&bill.remark)
        .bind(&bill.reason)
        .bind(bill.responsible_employee_id.map(|id| id.to_string()))
        .bind(bill.version)
        .bind(support::timestamp(bill.created_at))
        .bind(support::timestamp(bill.updated_at))
        .bind(i64::from(bill.bill_type == StockBillType::CostAdjust))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        for line in &bill.details {
            let mut line = line.clone();
            if bill.bill_type == StockBillType::Check {
                let warehouse_id = bill
                    .warehouse_id
                    .ok_or_else(|| AppError::validation("盘点单缺少仓库"))?;
                let snapshot: (i64, Option<String>) = sqlx::query_as(
                    "SELECT COALESCE((SELECT qty FROM stocks WHERE tenant_id=?1 \
                      AND warehouse_id=?2 AND sku_id=?3 AND batch_no=?4),0), \
                     (SELECT expire_date FROM stocks WHERE tenant_id=?1 \
                      AND warehouse_id=?2 AND sku_id=?3 AND batch_no=?4)",
                )
                .bind(bill.tenant_id.to_string())
                .bind(warehouse_id.to_string())
                .bind(line.sku_id.to_string())
                .bind(&line.batch_no)
                .fetch_one(&mut *tx)
                .await
                .map_err(InfraError::from)?;
                line.quantity = Qty4::from_raw(snapshot.0);
                if line.expire_date.is_none() {
                    line.expire_date = snapshot
                        .1
                        .as_deref()
                        .map(|value| {
                            chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
                                .map_err(|_| InfraError::message("库存批次效期格式无效"))
                        })
                        .transpose()?;
                }
            }
            insert_detail(&mut tx, bill, &line).await?;
        }
        let saved = find_bill_tx(&mut tx, bill.tenant_id, bill.id).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: StockBillId,
    ) -> Result<Option<StockBill>, AppError> {
        let header = sqlx::query("SELECT * FROM stock_bills WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(InfraError::from)?;
        let Some(header) = header else {
            return Ok(None);
        };
        let details = sqlx::query(
            "SELECT * FROM stock_bill_details WHERE tenant_id=?1 AND bill_id=?2 ORDER BY line_no",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let details = details
            .iter()
            .map(map_detail)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(map_bill(&header, details)?))
    }

    async fn save_status(
        &self,
        bill: &StockBill,
        idempotency_key: &str,
    ) -> Result<StockBill, AppError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        if let Some(existing) = find_idempotent_bill(
            &mut tx,
            bill.tenant_id,
            idempotency_key,
            "stock_bill.status",
            Some(bill.id),
        )
        .await?
        {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(existing);
        }
        if let Some(closed_period) =
            closed_period_for_bill(&mut tx, bill.tenant_id, bill.id).await?
        {
            return Err(closed_period_error(&closed_period));
        }
        reserve_bill_key(
            &mut tx,
            bill.tenant_id,
            idempotency_key,
            "stock_bill.status",
            &bill.id.to_string(),
        )
        .await?;
        let current = find_bill_tx(&mut tx, bill.tenant_id, bill.id).await?;
        current.status.transition(bill.status)?;
        let result = sqlx::query(
            "UPDATE stock_bills SET status=?3,version=version+1,updated_at=?4 \
             WHERE tenant_id=?1 AND id=?2 AND version=?5",
        )
        .bind(bill.tenant_id.to_string())
        .bind(bill.id.to_string())
        .bind(bill.status.as_str())
        .bind(support::timestamp(bill.updated_at))
        .bind(bill.version)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if result.rows_affected() != 1 {
            return Err(AppError::conflict("单据已被其他操作修改，请重新加载"));
        }
        let saved = find_bill_tx(&mut tx, bill.tenant_id, bill.id).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    /// Posts all requested lines in one immediate transaction. The caller must
    /// already have checked warehouse write permission and period locks.
    async fn execute(
        &self,
        tenant_id: TenantId,
        command: ExecuteStockBill,
    ) -> Result<StockBill, AppError> {
        let command = &command;
        if command.idempotency_key.trim().is_empty() {
            return Err(AppError::validation("执行单据需要 Idempotency-Key"));
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let header = sqlx::query("SELECT * FROM stock_bills WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(command.bill_id.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::from(DomainError::not_found("库存单据不存在")))?;
        let mut bill = map_bill(
            &header,
            load_details_tx(&mut tx, tenant_id, command.bill_id).await?,
        )?;
        let expected_version = bill.version;
        let existing = sqlx::query(
            "SELECT id FROM stock_bill_executions \
             WHERE tenant_id=?1 AND bill_id=?2 AND idempotency_key=?3 LIMIT 1",
        )
        .bind(tenant_id.to_string())
        .bind(bill.id.to_string())
        .bind(&command.idempotency_key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if existing.is_some() {
            // Replay must succeed even after the bill reached closed/void.
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(bill);
        }

        // Period lock: a closed accounting period must reject new postings.
        // First-time executions only; idempotent replays already succeeded
        // before the period was closed and must keep returning the saved result.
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
            let result = execute_special(&mut tx, &mut bill, command, expected_version).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(result);
        }

        let is_cost_adjust_type = bill.bill_type == StockBillType::CostAdjust;
        let requested: HashMap<StockBillDetailId, (Qty4, Option<Uuid>)> =
            if command.lines.is_empty() {
                bill.details
                    .iter()
                    .map(|line| {
                        (
                            line.id,
                            (
                                if is_cost_adjust_type {
                                    // CostAdjust executes each line exactly once; the
                                    // nominal quantity is not used by the ledger.
                                    if line.executed_quantity.raw() == 0 {
                                        line.quantity
                                    } else {
                                        Qty4::ZERO
                                    }
                                } else {
                                    line.remaining_quantity().unwrap_or(Qty4::ZERO)
                                },
                                None,
                            ),
                        )
                    })
                    .filter(|(_, (qty, _))| qty.raw() > 0)
                    .collect()
            } else {
                command
                    .lines
                    .iter()
                    .map(|line| {
                        (
                            line.detail_id,
                            (line.quantity, line.cost_layer_id.map(|id| id.as_uuid())),
                        )
                    })
                    .collect()
            };
        if requested.is_empty() {
            return Err(AppError::validation("没有可执行的剩余数量"));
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

        for line in &mut bill.details {
            let is_cost_adjust = bill.bill_type == StockBillType::CostAdjust;
            let Some(&(quantity, cost_layer_id)) = requested.get(&line.id) else {
                continue;
            };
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
                // CostAdjust never moves quantity even if the detail carried
                // a nominal quantity for approval/documentation purposes.
                quantity: if is_cost_adjust { Qty4::ZERO } else { quantity },
                unit_cost: line.unit_price.unwrap_or(Price6::ZERO),
                cost_override: None,
                cost_layer_id,
                allow_negative_stock: false,
                expired_release: command.release_expired,
                released_reserved_quantity: Qty4::ZERO,
                reference_type: "stock_bill".into(),
                reference_id: bill.id.to_string(),
                bill_id: Some(bill.id),
                bill_detail_id: Some(line.id),
                source_line_key: format!("{}:{}", line.id, command.idempotency_key),
                request_key: command.idempotency_key.clone(),
                occurred_at: bill.updated_at,
            };
            // Inline posting keeps bill execution and stock/cost rows in one tx.
            let posted = super::ledger_sqlite::post_in_transaction(&mut tx, &entry).await?;
            line.cost_amount = Some(
                line.cost_amount
                    .unwrap_or(Money4::ZERO)
                    .checked_add(posted.cost_amount)?,
            );
            // A cost-adjust line is a one-shot operation. Ignore the nominal
            // quantity supplied in ExecuteStockBillLine for completion too.
            let execution_qty = if is_cost_adjust {
                line.quantity
            } else {
                quantity
            };
            line.record_execution(execution_qty)?;
            if line.executed_quantity.raw() > 0 {
                line.cost_price = Some(Price6::from_amount_and_qty(
                    line.cost_amount.unwrap_or(Money4::ZERO),
                    line.executed_quantity,
                )?);
            }
            sqlx::query(
                "UPDATE stock_bill_details SET executed_qty=?3,cost_price=?4,cost_amount=?5 \
                 WHERE tenant_id=?1 AND id=?2",
            )
            .bind(tenant_id.to_string())
            .bind(line.id.to_string())
            .bind(line.executed_quantity.raw())
            .bind(line.cost_price.map(Price6::raw))
            .bind(line.cost_amount.map(Money4::raw))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            sqlx::query(
                "INSERT INTO stock_bill_executions \
                 (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount, \
                  idempotency_key,executed_at,stock_flow_id,stock_cost_flow_id) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            )
            .bind(StockFlowId::new().to_string())
            .bind(tenant_id.to_string())
            .bind(bill.id.to_string())
            .bind(line.id.to_string())
            .bind(direction.as_str())
            .bind(if is_cost_adjust { 0 } else { quantity.raw() })
            .bind(posted.cost_amount.raw())
            .bind(&command.idempotency_key)
            .bind(support::timestamp(bill.updated_at))
            .bind(posted.stock_flow_id.map(|id| id.to_string()))
            .bind(posted.stock_cost_flow_id.map(|id| id.to_string()))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }

        bill.status = if bill.all_lines_executed() {
            StockBillStatus::Closed
        } else {
            StockBillStatus::Executing
        };
        bill.version += 1;
        bill.updated_at = chrono::Utc::now();
        let updated = sqlx::query(
            "UPDATE stock_bills SET status=?3,version=version+1,updated_at=?4 \
             WHERE tenant_id=?1 AND id=?2 AND version=?5",
        )
        .bind(tenant_id.to_string())
        .bind(bill.id.to_string())
        .bind(bill.status.as_str())
        .bind(support::timestamp(bill.updated_at))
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
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let bill = super::stock_bill_reverse_sqlite::reverse_execute(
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
        let mut count = QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM stock_bills b WHERE ");
        push_filters(&mut count, tenant_id, readable_warehouse_ids, &filter);
        let total: i64 = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(InfraError::from)?;

        let mut query = QueryBuilder::<Sqlite>::new(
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
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        let mut items = Vec::with_capacity(rows.len());
        for row in &rows {
            let id: String = row.try_get("id").map_err(InfraError::from)?;
            let id = StockBillId::from_uuid(
                id.parse()
                    .map_err(|_| AppError::infrastructure("单据 ID 无效"))?,
            );
            let details = sqlx::query(
                "SELECT * FROM stock_bill_details WHERE tenant_id=?1 AND bill_id=?2 ORDER BY line_no",
            )
            .bind(tenant_id.to_string())
            .bind(id.to_string())
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
            let details = details
                .iter()
                .map(map_detail)
                .collect::<Result<Vec<_>, _>>()?;
            let bill = map_bill(row, details)?;
            items.push(StockBillListItem {
                bill,
                detail_count: row.try_get("detail_count").map_err(InfraError::from)?,
                total_amount: Money4::from_raw(
                    row.try_get("total_amount").map_err(InfraError::from)?,
                ),
                total_cost_amount: Money4::from_raw(
                    row.try_get("total_cost_amount").map_err(InfraError::from)?,
                ),
            });
        }
        Ok(Page { items, total })
    }

    async fn receive_transit(
        &self,
        tenant_id: TenantId,
        command: ReceiveTransitBill,
    ) -> Result<StockBill, AppError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let header = sqlx::query("SELECT * FROM stock_bills WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(command.bill_id.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::from(DomainError::not_found("库存单据不存在")))?;
        let mut bill = map_bill(
            &header,
            load_details_tx(&mut tx, tenant_id, command.bill_id).await?,
        )?;
        let expected_version = bill.version;
        if bill.bill_type != StockBillType::Transfer || bill.transit_warehouse_id.is_none() {
            return Err(AppError::validation("只有在途调拨单可以确认到货"));
        }
        let existing = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM stock_bill_executions \
             WHERE tenant_id=?1 AND bill_id=?2 \
               AND idempotency_key IN (?3, ?3 || ':shortage')",
        )
        .bind(tenant_id.to_string())
        .bind(bill.id.to_string())
        .bind(&command.idempotency_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if existing > 0 {
            // Replay is keyed even after the bill closed; no stock or status
            // update is performed on this path.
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
        let occurred_at = chrono::Utc::now();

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
        let requested: HashMap<StockBillDetailId, (Qty4, Option<Uuid>)> =
            if command.lines.is_empty() {
                in_transit_by_line
                    .iter()
                    .map(|(id, qty)| {
                        (
                            *id,
                            (if command.shortage { Qty4::ZERO } else { *qty }, None),
                        )
                    })
                    .collect()
            } else {
                let mut scoped = HashMap::new();
                for line in &command.lines {
                    let Some(&in_transit) = in_transit_by_line.get(&line.detail_id) else {
                        return Err(AppError::validation("到货明细不属于当前单据"));
                    };
                    if scoped
                        .insert(
                            line.detail_id,
                            (line.quantity, line.cost_layer_id.map(|id| id.as_uuid())),
                        )
                        .is_some()
                    {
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
        if !command.shortage && !requested.values().any(|(qty, _)| qty.raw() > 0) {
            return Err(AppError::validation("到货数量必须大于 0"));
        }

        for line in &mut bill.details {
            let Some(&(want, cost_layer_id)) = requested.get(&line.id) else {
                continue;
            };
            let in_transit = in_transit_by_line[&line.id];
            if want.raw() > 0 {
                let mut out_entry = special_entry(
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
                out_entry.cost_layer_id = cost_layer_id;
                let posted = super::ledger_sqlite::post_in_transaction(&mut tx, &out_entry).await?;
                post_transfer_receipts(
                    &mut tx,
                    tenant_id,
                    bill_id,
                    occurred_at,
                    line,
                    &command.idempotency_key,
                    target,
                    want,
                    "receive",
                    false,
                    &posted,
                )
                .await?;
                sqlx::query(
                    "INSERT INTO stock_bill_executions \
                     (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount, \
                      idempotency_key,executed_at,stage) \
                     VALUES (?1,?2,?3,?4,'in',?5,?6,?7,?8,'receive')",
                )
                .bind(StockFlowId::new().to_string())
                .bind(tenant_id.to_string())
                .bind(bill_id.to_string())
                .bind(line.id.to_string())
                .bind(want.raw())
                .bind(posted.cost_amount.raw())
                .bind(&command.idempotency_key)
                .bind(support::timestamp(occurred_at))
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
                    let posted =
                        super::ledger_sqlite::post_in_transaction(&mut tx, &loss_entry).await?;
                    sqlx::query(
                        "INSERT INTO stock_bill_executions \
                         (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount, \
                          idempotency_key,executed_at,stage) \
                         VALUES (?1,?2,?3,?4,'out',?5,?6,?7,?8,'shortage')",
                    )
                    .bind(StockFlowId::new().to_string())
                    .bind(tenant_id.to_string())
                    .bind(bill_id.to_string())
                    .bind(line.id.to_string())
                    .bind(left.raw())
                    .bind(posted.cost_amount.raw())
                    .bind(format!("{}:shortage", command.idempotency_key))
                    .bind(support::timestamp(occurred_at))
                    .execute(&mut *tx)
                    .await
                    .map_err(InfraError::from)?;
                }
            }
        }

        // Closed when nothing stays in transit for every detail.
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
            "UPDATE stock_bills SET status=?3,version=version+1,updated_at=?4 \
             WHERE tenant_id=?1 AND id=?2 AND version=?5",
        )
        .bind(tenant_id.to_string())
        .bind(bill_id.to_string())
        .bind(bill.status.as_str())
        .bind(support::timestamp(occurred_at))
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
            "SELECT value_json FROM system_settings \
             WHERE tenant_id=?1 AND setting_key='transfer.transit_warehouse_id'",
        )
        .bind(tenant_id.to_string())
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
        let id: uuid::Uuid = text
            .parse()
            .map_err(|_| AppError::infrastructure("在途仓配置不是有效 UUID"))?;
        Ok(Some(WarehouseId::from_uuid(id)))
    }

    async fn recount_check(
        &self,
        tenant_id: TenantId,
        bill_id: StockBillId,
    ) -> Result<(StockBill, Vec<jxc_application::RecountLine>), AppError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let header = sqlx::query("SELECT * FROM stock_bills WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(bill_id.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::from(DomainError::not_found("库存单据不存在")))?;
        let mut bill = map_bill(&header, load_details_tx(&mut tx, tenant_id, bill_id).await?)?;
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
        let expected_version = bill.version;
        let mut changes = Vec::new();
        for line in &mut bill.details {
            let current: (i64, Option<String>) = sqlx::query_as(
                "SELECT COALESCE((SELECT qty FROM stocks WHERE tenant_id=?1 \
                  AND warehouse_id=?2 AND sku_id=?3 AND batch_no=?4),0), \
                 (SELECT expire_date FROM stocks WHERE tenant_id=?1 \
                  AND warehouse_id=?2 AND sku_id=?3 AND batch_no=?4)",
            )
            .bind(tenant_id.to_string())
            .bind(warehouse_id.to_string())
            .bind(line.sku_id.to_string())
            .bind(&line.batch_no)
            .fetch_one(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            let previous = line.quantity;
            let current_qty = Qty4::from_raw(current.0);
            let expire_date = current
                .1
                .as_deref()
                .map(|value| {
                    chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
                        .map_err(|_| InfraError::message("库存批次效期格式无效"))
                })
                .transpose()?;
            if previous != current_qty || line.expire_date != expire_date {
                changes.push(jxc_application::RecountLine {
                    detail_id: line.id,
                    line_no: line.line_no,
                    previous_quantity: previous,
                    current_quantity: current_qty,
                    expire_date,
                });
            }
            line.quantity = current_qty;
            line.expire_date = expire_date;
            sqlx::query(
                "UPDATE stock_bill_details SET qty=?3,expire_date=?4 \
                 WHERE tenant_id=?1 AND id=?2",
            )
            .bind(tenant_id.to_string())
            .bind(line.id.to_string())
            .bind(current_qty.raw())
            .bind(expire_date)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        bill.version += 1;
        bill.updated_at = chrono::Utc::now();
        let updated = sqlx::query(
            "UPDATE stock_bills SET version=version+1,updated_at=?3 \
             WHERE tenant_id=?1 AND id=?2 AND version=?4",
        )
        .bind(tenant_id.to_string())
        .bind(bill_id.to_string())
        .bind(support::timestamp(bill.updated_at))
        .bind(expected_version)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if updated.rows_affected() != 1 {
            return Err(AppError::conflict("盘点单已被其他操作修改，请重试"));
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok((bill, changes))
    }

    async fn count_policy(
        &self,
        tenant_id: TenantId,
    ) -> Result<jxc_application::CountPolicy, AppError> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT setting_key,value_json FROM system_settings \
             WHERE tenant_id=?1 AND setting_key IN \
             ('inventory.check.freeze_mode','inventory.check.gain_cost_method')",
        )
        .bind(tenant_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let mut policy = jxc_application::CountPolicy {
            freeze_mode: CountFreezeMode::default(),
            gain_cost_method: CheckGainCostMethod::default(),
        };
        for (key, raw) in rows {
            let value: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|error| AppError::infrastructure(format!("盘点配置无效: {error}")))?;
            let text = value.as_str().unwrap_or_default();
            match key.as_str() {
                CHECK_FREEZE_MODE_SETTING_KEY => {
                    policy.freeze_mode = CountFreezeMode::parse(text)
                        .ok_or_else(|| AppError::infrastructure("盘点冻结策略无效"))?;
                }
                CHECK_GAIN_COST_METHOD_SETTING_KEY => {
                    policy.gain_cost_method = CheckGainCostMethod::parse(text)
                        .ok_or_else(|| AppError::infrastructure("盘盈成本策略无效"))?;
                }
                _ => {}
            }
        }
        Ok(policy)
    }
}

async fn stage_qty(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    detail_id: StockBillDetailId,
    stage: &str,
) -> Result<Qty4, AppError> {
    let raw: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(qty),0) FROM stock_bill_executions \
         WHERE tenant_id=?1 AND bill_detail_id=?2 AND stage=?3 \
           AND reversed=0 AND reversal_key IS NULL",
    )
    .bind(tenant_id.to_string())
    .bind(detail_id.to_string())
    .bind(stage)
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(Qty4::from_raw(raw))
}

fn push_filters(
    query: &mut QueryBuilder<Sqlite>,
    tenant_id: TenantId,
    readable_warehouse_ids: &BTreeSet<WarehouseId>,
    filter: &StockBillFilter,
) {
    query.push("b.tenant_id=").push_bind(tenant_id.to_string());
    query.push(" AND (b.warehouse_id IS NULL OR b.warehouse_id IN (");
    let mut separated = query.separated(", ");
    for id in readable_warehouse_ids {
        separated.push_bind(id.to_string());
    }
    separated.push_unseparated("))");
    query.push(" AND (b.target_warehouse_id IS NULL OR b.target_warehouse_id IN (");
    let mut separated = query.separated(", ");
    for id in readable_warehouse_ids {
        separated.push_bind(id.to_string());
    }
    separated.push_unseparated("))");
    query.push(" AND (b.transit_warehouse_id IS NULL OR b.transit_warehouse_id IN (");
    let mut separated = query.separated(", ");
    for id in readable_warehouse_ids {
        separated.push_bind(id.to_string());
    }
    separated.push_unseparated("))");
    if let Some(bill_type) = filter.bill_type {
        if bill_type == StockBillType::CostAdjust {
            query.push(" AND b.is_cost_adjust=1");
        } else {
            query
                .push(" AND b.bill_type=")
                .push_bind(bill_type.as_str())
                .push(" AND b.is_cost_adjust=0");
        }
    }
    if let Some(status) = filter.status {
        query.push(" AND b.status=").push_bind(status.as_str());
    }
    if let Some(warehouse_id) = filter.warehouse_id {
        query
            .push(" AND (b.warehouse_id=")
            .push_bind(warehouse_id.to_string())
            .push(" OR b.target_warehouse_id=")
            .push_bind(warehouse_id.to_string())
            .push(")");
    }
    if let Some(sku_id) = filter.sku_id {
        query
            .push(" AND EXISTS (SELECT 1 FROM stock_bill_details fd WHERE fd.tenant_id=b.tenant_id AND fd.bill_id=b.id AND fd.sku_id=")
            .push_bind(sku_id.to_string())
            .push(")");
    }
    if let Some(order_id) = filter.legacy_order_id {
        query
            .push(" AND b.legacy_order_id=")
            .push_bind(order_id.to_string());
    }
    if let Some(source_doc_no) = &filter.source_doc_no {
        query
            .push(" AND b.source_doc_no=")
            .push_bind(source_doc_no.clone());
    }
    if let Some(from) = filter.date_from {
        query
            .push(" AND b.bill_date>=")
            .push_bind(support::timestamp(from));
    }
    if let Some(to) = filter.date_to {
        query
            .push(" AND b.bill_date<")
            .push_bind(support::timestamp(to));
    }
}

async fn execute_special(
    tx: &mut sqlx::SqliteConnection,
    bill: &mut StockBill,
    command: &ExecuteStockBill,
    expected_version: i64,
) -> Result<StockBill, AppError> {
    bill.validate_operation_requirements()?;
    if let Some(employee_id) = bill.responsible_employee_id {
        let exists = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM employees WHERE tenant_id=?1 AND id=?2",
        )
        .bind(bill.tenant_id.to_string())
        .bind(employee_id.to_string())
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if exists != 1 {
            return Err(AppError::validation("责任人不属于当前租户"));
        }
    }
    let requested: HashMap<StockBillDetailId, (Qty4, Option<Uuid>)> = if command.lines.is_empty() {
        bill.details
            .iter()
            .map(|line| (line.id, (line.quantity, None)))
            .collect()
    } else {
        command
            .lines
            .iter()
            .map(|line| {
                (
                    line.detail_id,
                    (line.quantity, line.cost_layer_id.map(|id| id.as_uuid())),
                )
            })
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
        let Some(&(input_qty, cost_layer_id)) = requested.get(&line.id) else {
            continue;
        };
        if execution_exists(tx, bill.tenant_id, &command.idempotency_key, line.id).await? {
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
                let current_qty = sqlx::query_scalar::<_, i64>(
                    "SELECT COALESCE((SELECT qty FROM stocks WHERE tenant_id=?1 \
                      AND warehouse_id=?2 AND sku_id=?3 AND batch_no=?4),0)",
                )
                .bind(bill.tenant_id.to_string())
                .bind(source_warehouse.to_string())
                .bind(line.sku_id.to_string())
                .bind(&line.batch_no)
                .fetch_one(&mut *tx)
                .await
                .map_err(InfraError::from)?;
                if current_qty != line.quantity.raw() {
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
            validate_return_quantity(tx, tenant_id, bill_id, bill.source_bill_id, line, input_qty)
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
            let mut out_entry = special_entry(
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
            if direction == LedgerDirection::Out {
                out_entry.cost_layer_id = cost_layer_id;
            }
            let posted = super::ledger_sqlite::post_in_transaction(&mut *tx, &out_entry).await?;
            line.cost_amount = Some(
                line.cost_amount
                    .unwrap_or(Money4::ZERO)
                    .checked_add(posted.cost_amount)?,
            );

            if bill_type == StockBillType::Transfer {
                // Immediate transfers land at the target; in-transit
                // transfers first land at the transit warehouse.
                let destination = if in_transit {
                    transit_warehouse
                } else {
                    target_warehouse
                };
                let target =
                    destination.ok_or_else(|| AppError::validation("调拨单缺少目标仓库"))?;
                post_transfer_receipts(
                    &mut *tx,
                    tenant_id,
                    bill_id,
                    occurred_at,
                    line,
                    &command.idempotency_key,
                    target,
                    qty,
                    ship_stage,
                    command.release_expired,
                    &posted,
                )
                .await?;
                // Bill detail cost represents the transferred source cost once;
                // the target receipt cost lives in stock_cost_flows.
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
        sqlx::query(
            "UPDATE stock_bill_details SET executed_qty=?3,counted_qty=?4,cost_price=?5,cost_amount=?6 \
             WHERE tenant_id=?1 AND id=?2",
        )
        .bind(bill.tenant_id.to_string())
        .bind(line.id.to_string())
        .bind(line.executed_quantity.raw())
        .bind(line.counted_quantity.map(Qty4::raw))
        .bind(line.cost_price.map(Price6::raw))
        .bind(line.cost_amount.map(Money4::raw))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        let execution_direction = if bill_type == StockBillType::Transfer {
            LedgerDirection::Out
        } else {
            direction
        };
        sqlx::query(
            "INSERT INTO stock_bill_executions \
             (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount,idempotency_key,executed_at,stage) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        )
        .bind(StockFlowId::new().to_string())
        .bind(bill.tenant_id.to_string())
        .bind(bill.id.to_string())
        .bind(line.id.to_string())
        .bind(execution_direction.as_str())
        .bind(qty.raw())
        .bind(line.cost_amount.unwrap_or(Money4::ZERO).raw())
        .bind(&command.idempotency_key)
        .bind(support::timestamp(bill.updated_at))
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
        // In-transit transfers close only after the receipt stage.
        StockBillStatus::Executing
    } else if bill.all_lines_executed() {
        StockBillStatus::Closed
    } else {
        StockBillStatus::Executing
    };
    bill.version += 1;
    bill.updated_at = chrono::Utc::now();
    let updated = sqlx::query(
        "UPDATE stock_bills SET status=?3,version=version+1,updated_at=?4 \
         WHERE tenant_id=?1 AND id=?2 AND version=?5",
    )
    .bind(bill.tenant_id.to_string())
    .bind(bill.id.to_string())
    .bind(bill.status.as_str())
    .bind(support::timestamp(bill.updated_at))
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
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
) -> Result<CheckGainCostMethod, AppError> {
    let raw: Option<String> = sqlx::query_scalar(
        "SELECT value_json FROM system_settings \
         WHERE tenant_id=?1 AND setting_key='inventory.check.gain_cost_method'",
    )
    .bind(tenant_id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let Some(raw) = raw else {
        return Ok(CheckGainCostMethod::default());
    };
    let value: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|_| AppError::infrastructure("盘盈成本策略配置不是合法 JSON"))?;
    CheckGainCostMethod::parse(value.as_str().unwrap_or_default())
        .ok_or_else(|| AppError::infrastructure("盘盈成本策略无效"))
}

async fn check_gain_unit_cost(
    tx: &mut sqlx::SqliteConnection,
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
            let row: Option<(i64, i64)> = sqlx::query_as(
                "SELECT qty,avg_cost FROM stocks WHERE tenant_id=?1 \
                 AND warehouse_id=?2 AND sku_id=?3 AND batch_no=?4",
            )
            .bind(tenant_id.to_string())
            .bind(warehouse_id.to_string())
            .bind(line.sku_id.to_string())
            .bind(&line.batch_no)
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            match row {
                Some((qty, avg_cost)) if qty > 0 => Ok(Price6::from_raw(avg_cost)),
                _ => Err(AppError::validation(
                    "盘盈批次没有正库存均价，无法按 average 确定成本；请改用 last_receipt 或 specified",
                )),
            }
        }
        CheckGainCostMethod::LastReceipt => {
            let cost: Option<i64> = sqlx::query_scalar(
                "SELECT f.unit_cost FROM stock_cost_flows f \
                 JOIN stock_bills b ON b.tenant_id=f.tenant_id AND b.id=f.bill_id \
                 WHERE f.tenant_id=?1 AND f.warehouse_id=?2 AND f.sku_id=?3 \
                   AND f.batch_no=?4 AND f.direction='in' AND f.reversed=0 \
                   AND b.bill_type<>'check' \
                 ORDER BY f.occurred_at DESC,f.id DESC LIMIT 1",
            )
            .bind(tenant_id.to_string())
            .bind(warehouse_id.to_string())
            .bind(line.sku_id.to_string())
            .bind(&line.batch_no)
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?;
            cost.map(Price6::from_raw).ok_or_else(|| {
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
    occurred_at: chrono::DateTime<chrono::Utc>,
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

/// Rebuild the receiving side from the exact cost flows consumed at the
/// source. Layered methods get one target layer per source layer; moving
/// average gets its single ordinary receipt.
#[allow(clippy::too_many_arguments)]
async fn post_transfer_receipts(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
    occurred_at: chrono::DateTime<chrono::Utc>,
    line: &StockBillDetail,
    command_key: &str,
    target: WarehouseId,
    quantity: Qty4,
    stage: &str,
    release_expired: bool,
    posted: &LedgerResult,
) -> Result<(), AppError> {
    if posted.replayed {
        return Ok(());
    }
    let movements: Vec<(Qty4, Price6)> = if posted.cost_movements.is_empty() {
        vec![(quantity, posted.cost_unit_price)]
    } else {
        posted
            .cost_movements
            .iter()
            .map(|movement| (movement.quantity, movement.unit_cost))
            .collect()
    };
    for (index, (qty, unit_cost)) in movements.into_iter().enumerate() {
        let mut entry = special_entry(
            tenant_id,
            bill_id,
            StockBillType::Transfer,
            occurred_at,
            line,
            command_key,
            target,
            LedgerDirection::In,
            qty,
            unit_cost,
            stage,
            release_expired,
        );
        entry.source_line_key = format!("{}:layer-{index}", entry.source_line_key);
        super::ledger_sqlite::post_in_transaction(tx, &entry).await?;
    }
    Ok(())
}

async fn execution_exists(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    key: &str,
    detail_id: StockBillDetailId,
) -> Result<bool, AppError> {
    let row = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM stock_bill_executions \
         WHERE tenant_id=?1 AND idempotency_key=?2 AND bill_detail_id=?3",
    )
    .bind(tenant_id.to_string())
    .bind(key)
    .bind(detail_id.to_string())
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(row > 0)
}

async fn validate_return_quantity(
    tx: &mut sqlx::SqliteConnection,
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
    let source = find_bill_tx(tx, tenant_id, source_bill_id).await?;
    let source_detail = source
        .details
        .iter()
        .find(|detail| detail.id.to_string() == source_detail_id)
        .ok_or_else(|| AppError::validation("来源明细不属于来源单"))?;
    if source_detail.sku_id != line.sku_id {
        return Err(AppError::validation("退货 SKU 与来源明细不一致"));
    }
    let already_returned = sqlx::query_scalar::<_, i64>(
        "SELECT COALESCE(SUM(e.qty),0) FROM stock_bill_executions e \
         JOIN stock_bill_details d ON d.tenant_id=e.tenant_id AND d.id=e.bill_detail_id \
         WHERE e.tenant_id=?1 AND d.source_detail_id=?2 AND e.bill_id<>?3 \
           AND e.reversed=0 AND e.reversal_key IS NULL",
    )
    .bind(tenant_id.to_string())
    .bind(source_detail_id)
    .bind(bill_id.to_string())
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let returned = Qty4::from_raw(already_returned);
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
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    bill_type: StockBillType,
    line: &StockBillDetail,
) -> Result<Price6, AppError> {
    let source_detail_id = line
        .source_detail_id
        .as_deref()
        .ok_or_else(|| AppError::validation("退货明细缺少来源明细"))?;
    let row = sqlx::query(
        "SELECT direction,SUM(cost_amount) AS cost_amount,SUM(qty) AS qty \
         FROM stock_bill_executions \
         WHERE tenant_id=?1 AND bill_detail_id=?2 \
           AND reversed=0 AND reversal_key IS NULL GROUP BY direction",
    )
    .bind(tenant_id.to_string())
    .bind(source_detail_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?
    .ok_or_else(|| AppError::validation("来源明细尚无已执行成本，不能退货"))?;
    let direction: String = row.try_get("direction").map_err(InfraError::from)?;
    let expected = match bill_type {
        StockBillType::ReturnIn => "out",
        StockBillType::ReturnOut => "in",
        _ => unreachable!(),
    };
    if direction != expected {
        return Err(AppError::validation("退货类型与来源单方向不一致"));
    }
    let amount = Money4::from_raw(row.try_get("cost_amount").map_err(InfraError::from)?);
    let qty = Qty4::from_raw(row.try_get("qty").map_err(InfraError::from)?);
    Price6::from_amount_and_qty(amount, qty).map_err(AppError::from)
}

async fn reserve_bill_key(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    key: &str,
    operation: &str,
    bill_id: &str,
) -> Result<(), AppError> {
    let inserted = sqlx::query(
        "INSERT INTO idempotency_records \
         (id,tenant_id,idempotency_key,operation,reference_type,reference_id) \
         VALUES (?1,?2,?3,?4,'stock_bill',?5) \
         ON CONFLICT (tenant_id,idempotency_key) DO NOTHING",
    )
    .bind(uuid::Uuid::now_v7().to_string())
    .bind(tenant_id.to_string())
    .bind(key)
    .bind(operation)
    .bind(bill_id)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?
    .rows_affected();
    if inserted != 1 {
        let existing: String = sqlx::query_scalar(
            "SELECT operation FROM idempotency_records WHERE tenant_id=?1 AND idempotency_key=?2",
        )
        .bind(tenant_id.to_string())
        .bind(key)
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if existing != operation {
            return Err(AppError::conflict("幂等键已用于其他操作"));
        }
        return Err(AppError::conflict("幂等键已存在，请使用首次请求结果"));
    }
    Ok(())
}

async fn find_idempotent_bill(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    key: &str,
    expected_operation: &str,
    expected_reference: Option<StockBillId>,
) -> Result<Option<StockBill>, AppError> {
    let row = sqlx::query(
        "SELECT operation, reference_id FROM idempotency_records \
         WHERE tenant_id=?1 AND idempotency_key=?2",
    )
    .bind(tenant_id.to_string())
    .bind(key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let operation: String = row.try_get("operation").map_err(InfraError::from)?;
    if operation != expected_operation {
        return Err(AppError::conflict("幂等键已用于其他操作"));
    }
    let reference: String = row.try_get("reference_id").map_err(InfraError::from)?;
    let bill_id: StockBillId = reference
        .parse::<uuid::Uuid>()
        .map_err(|_| AppError::conflict("幂等记录的单据引用无效"))?
        .into();
    if let Some(expected) = expected_reference
        && bill_id != expected
    {
        return Err(AppError::conflict("幂等键已用于其他单据"));
    }
    find_bill_tx(tx, tenant_id, bill_id).await.map(Some)
}

async fn find_bill_tx(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
) -> Result<StockBill, AppError> {
    let header = sqlx::query("SELECT * FROM stock_bills WHERE tenant_id=?1 AND id=?2")
        .bind(tenant_id.to_string())
        .bind(bill_id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::not_found("库存单据不存在"))?;
    let details = load_details_tx(tx, tenant_id, bill_id).await?;
    map_bill(&header, details)
}

async fn insert_detail(
    tx: &mut sqlx::SqliteConnection,
    bill: &StockBill,
    line: &StockBillDetail,
) -> Result<(), InfraError> {
    sqlx::query(
        "INSERT INTO stock_bill_details \
         (id,tenant_id,bill_id,line_no,sku_id,batch_no,expire_date,qty,executed_qty, \
          unit_price,amount,cost_price,cost_amount,source_detail_id,remark, \
          post_direction,counted_qty) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
    )
    .bind(line.id.to_string())
    .bind(line.tenant_id.to_string())
    .bind(bill.id.to_string())
    .bind(line.line_no)
    .bind(line.sku_id.to_string())
    .bind(&line.batch_no)
    .bind(line.expire_date)
    .bind(line.quantity.raw())
    .bind(line.executed_quantity.raw())
    .bind(line.unit_price.map(Price6::raw))
    .bind(line.amount.map(Money4::raw))
    .bind(line.cost_price.map(Price6::raw))
    .bind(line.cost_amount.map(Money4::raw))
    .bind(&line.source_detail_id)
    .bind(&line.remark)
    .bind(line.post_direction.map(|direction| direction.as_str()))
    .bind(line.counted_quantity.map(Qty4::raw))
    .execute(&mut *tx)
    .await?;
    Ok(())
}

pub(crate) async fn load_details_tx(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
) -> Result<Vec<StockBillDetail>, InfraError> {
    let rows = sqlx::query(
        "SELECT * FROM stock_bill_details WHERE tenant_id=?1 AND bill_id=?2 ORDER BY line_no",
    )
    .bind(tenant_id.to_string())
    .bind(bill_id.to_string())
    .fetch_all(&mut *tx)
    .await?;
    rows.iter().map(map_detail).collect()
}

fn parse_uuid(row: &sqlx::sqlite::SqliteRow, name: &str) -> Result<uuid::Uuid, InfraError> {
    support::text(row, name)?
        .parse()
        .map_err(|error| InfraError::message(format!("无效 UUID 字段 {name}: {error}")))
}

fn opt_uuid(row: &sqlx::sqlite::SqliteRow, name: &str) -> Result<Option<uuid::Uuid>, InfraError> {
    support::optional_text(row, name)?
        .map(|value| {
            value
                .parse()
                .map_err(|error| InfraError::message(format!("无效 UUID 字段 {name}: {error}")))
        })
        .transpose()
}

/// Check whether the bill's business month already has a closed accounting
/// period. Returns the period string (e.g. "2026-12") if closed, so the
/// caller can build a user-facing error. Returns `Ok(None)` when no closed
/// period exists — meaning the bill may still post.
pub(crate) async fn closed_period_for_bill(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
) -> Result<Option<String>, AppError> {
    let period: Option<String> = sqlx::query_scalar(
        "SELECT ap.period \
         FROM stock_bills sb \
         JOIN accounting_periods ap \
           ON ap.tenant_id = sb.tenant_id \
          AND ap.period = substr(sb.bill_date, 1, 7) \
         WHERE sb.tenant_id = ?1 AND sb.id = ?2 AND ap.status = 'closed'",
    )
    .bind(tenant_id.to_string())
    .bind(bill_id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(period)
}

async fn closed_period_for_date(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    date: chrono::DateTime<chrono::Utc>,
) -> Result<Option<String>, AppError> {
    let period = date.format("%Y-%m").to_string();
    let closed: Option<String> = sqlx::query_scalar(
        "SELECT period FROM accounting_periods \
         WHERE tenant_id=?1 AND period=?2 AND status='closed'",
    )
    .bind(tenant_id.to_string())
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

fn stored_bill_type(bill_type: StockBillType) -> &'static str {
    if bill_type == StockBillType::CostAdjust {
        // SQLite's historical stock_bills CHECK does not include cost_adjust;
        // is_cost_adjust=1 preserves the real type on read.
        StockBillType::OtherIn.as_str()
    } else {
        bill_type.as_str()
    }
}

pub(crate) fn map_bill(
    row: &sqlx::sqlite::SqliteRow,
    details: Vec<StockBillDetail>,
) -> Result<StockBill, AppError> {
    let status_text = support::text(row, "status")?;
    let status = match status_text.as_str() {
        "draft" => StockBillStatus::Draft,
        "submitted" => StockBillStatus::Submitted,
        "approved" => StockBillStatus::Approved,
        "executing" => StockBillStatus::Executing,
        "closed" => StockBillStatus::Closed,
        "void" => StockBillStatus::Void,
        other => return Err(DomainError::infrastructure(format!("未知单据状态 {other}")).into()),
    };
    let stored_type = StockBillType::parse(&support::text(row, "bill_type")?)?;
    let is_cost_adjust = row
        .try_get::<i64, _>("is_cost_adjust")
        .map_err(InfraError::from)?
        != 0;
    let bill_type = if is_cost_adjust {
        StockBillType::CostAdjust
    } else {
        stored_type
    };
    Ok(StockBill {
        id: parse_uuid(row, "id")?.into(),
        tenant_id: parse_uuid(row, "tenant_id")?.into(),
        bill_type,
        bill_no: support::text(row, "bill_no")?,
        bill_date: support::datetime(row, "bill_date")?,
        partner_id: opt_uuid(row, "partner_id")?.map(Into::into),
        warehouse_id: opt_uuid(row, "warehouse_id")?.map(Into::into),
        target_warehouse_id: opt_uuid(row, "target_warehouse_id")?.map(Into::into),
        transit_warehouse_id: opt_uuid(row, "transit_warehouse_id")?.map(Into::into),
        status,
        source_bill_id: opt_uuid(row, "source_bill_id")?.map(Into::into),
        legacy_order_id: opt_uuid(row, "legacy_order_id")?,
        source_doc_no: support::optional_text(row, "source_doc_no")?,
        remark: support::optional_text(row, "remark")?,
        reason: support::optional_text(row, "reason")?,
        responsible_employee_id: opt_uuid(row, "responsible_employee_id")?.map(Into::into),
        version: row.try_get("version").map_err(InfraError::from)?,
        created_at: support::datetime(row, "created_at")?,
        updated_at: support::datetime(row, "updated_at")?,
        details,
    })
}

fn map_detail(row: &sqlx::sqlite::SqliteRow) -> Result<StockBillDetail, InfraError> {
    Ok(StockBillDetail {
        id: parse_uuid(row, "id")?.into(),
        tenant_id: parse_uuid(row, "tenant_id")?.into(),
        bill_id: parse_uuid(row, "bill_id")?.into(),
        line_no: row.try_get("line_no")?,
        sku_id: parse_uuid(row, "sku_id")?.into(),
        batch_no: support::text(row, "batch_no")?,
        expire_date: support::optional_date(row, "expire_date")?,
        quantity: Qty4::from_raw(row.try_get("qty")?),
        executed_quantity: Qty4::from_raw(row.try_get("executed_qty")?),
        counted_quantity: row
            .try_get::<Option<i64>, _>("counted_qty")?
            .map(Qty4::from_raw),
        post_direction: support::optional_text(row, "post_direction")?
            .and_then(|value| BillDirection::parse(&value)),
        unit_price: row
            .try_get::<Option<i64>, _>("unit_price")?
            .map(Price6::from_raw),
        amount: row
            .try_get::<Option<i64>, _>("amount")?
            .map(Money4::from_raw),
        cost_price: row
            .try_get::<Option<i64>, _>("cost_price")?
            .map(Price6::from_raw),
        cost_amount: row
            .try_get::<Option<i64>, _>("cost_amount")?
            .map(Money4::from_raw),
        source_detail_id: support::optional_text(row, "source_detail_id")?,
        remark: support::optional_text(row, "remark")?,
    })
}

/// Reverse a previously-executed stock bill by posting the opposite direction
/// for each bill execution line, then marking the original flows as reversed.
/// Idempotent: a second call with the same request_key is a no-op once the
/// first reverse has been recorded. Returns the number of execution lines
/// that were reversed so the caller can update the bill status accordingly.
#[allow(dead_code)] // used by PG mirror + future HTTP endpoint wiring
pub(crate) async fn reverse_execute_stock_bill(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
    request_key: &str,
) -> Result<i32, AppError> {
    let reverse_key = format!("{bill_id}-reverse-{request_key}");

    // Idempotency: if we already recorded a reverse with this key, count it and return.
    let already: Option<i64> = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_bill_executions WHERE tenant_id=?1 AND bill_id=?2 AND idempotency_key=?3",
    )
    .bind(tenant_id.to_string())
    .bind(bill_id.to_string())
    .bind(&reverse_key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if already.unwrap_or(0) > 0 {
        return Ok(0);
    }

    // Load original executions that have flow refs (those are the ones we can reverse).
    #[derive(sqlx::FromRow)]
    struct ExecRow {
        bill_detail_id: String,
        direction: String,
        qty: i64,
        cost_amount: i64,
        stock_flow_id: Option<String>,
        stock_cost_flow_id: Option<String>,
    }
    let execs: Vec<ExecRow> = sqlx::query_as(
        "SELECT bill_detail_id, direction, qty, cost_amount, stock_flow_id, stock_cost_flow_id \
         FROM stock_bill_executions \
         WHERE tenant_id=?1 AND bill_id=?2 AND stock_flow_id IS NOT NULL \
         ORDER BY executed_at ASC",
    )
    .bind(tenant_id.to_string())
    .bind(bill_id.to_string())
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    if execs.is_empty() {
        return Err(AppError::conflict("没有可反审核的过账流水"));
    }

    let mut reversed_count = 0;

    for exec in execs {
        let detail_id = Uuid::parse_str(&exec.bill_detail_id)
            .map_err(|_| AppError::infrastructure("无效 detail_id"))?;
        let orig_flow_id = match exec.stock_flow_id {
            Some(id) => {
                Uuid::parse_str(&id).map_err(|_| AppError::infrastructure("无效 flow_id"))?
            }
            None => continue,
        };
        let orig_cost_flow_id = match exec.stock_cost_flow_id {
            Some(id) => {
                Uuid::parse_str(&id).map_err(|_| AppError::infrastructure("无效 cost_flow_id"))?
            }
            None => continue,
        };

        // Look up the original stock_flow for its warehouse/sku/batch so we
        // can build the reverse entry against the same stock row.
        #[derive(sqlx::FromRow)]
        struct FlowRow {
            warehouse_id: String,
            sku_id: String,
            batch_no: String,
            reference_type: String,
            reference_id: String,
            source_line_key: String,
        }
        let flow_row: FlowRow = sqlx::query_as(
            "SELECT warehouse_id, sku_id, batch_no, reference_type, reference_id, source_line_key \
             FROM stock_flows WHERE id=?1 AND tenant_id=?2",
        )
        .bind(orig_flow_id.to_string())
        .bind(tenant_id.to_string())
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        let direction = match exec.direction.as_str() {
            "in" => LedgerDirection::Out,
            "out" => LedgerDirection::In,
            other => return Err(AppError::infrastructure(format!("未知方向 {other}"))),
        };
        let quantity = Qty4::from_raw(exec.qty);
        let warehouse_id = WarehouseId::from_uuid(
            Uuid::parse_str(&flow_row.warehouse_id)
                .map_err(|_| AppError::infrastructure("无效 warehouse_id"))?,
        );
        let sku_id = SkuId::from_uuid(
            Uuid::parse_str(&flow_row.sku_id)
                .map_err(|_| AppError::infrastructure("无效 sku_id"))?,
        );
        let bill_detail_id = StockBillDetailId::from_uuid(detail_id);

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

        let result = crate::ledger_sqlite::post_in_transaction(&mut *tx, &entry).await?;

        // Mark original flows as reversed.
        sqlx::query(
            "UPDATE stock_flows SET reversed=1, reversal_of=?1 WHERE id=?2 AND tenant_id=?3",
        )
        .bind(result.stock_flow_id.map(|id| id.to_string()))
        .bind(orig_flow_id.to_string())
        .bind(tenant_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        sqlx::query(
            "UPDATE stock_cost_flows SET reversed=1, reversal_of=?1 WHERE id=?2 AND tenant_id=?3",
        )
        .bind(result.stock_cost_flow_id.map(|id| id.to_string()))
        .bind(orig_cost_flow_id.to_string())
        .bind(tenant_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        // Record the reverse execution so future calls are idempotent.
        sqlx::query(
            "INSERT INTO stock_bill_executions \
             (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount, \
              idempotency_key,executed_at,stock_flow_id,stock_cost_flow_id) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        )
        .bind(StockFlowId::new().to_string())
        .bind(tenant_id.to_string())
        .bind(bill_id.to_string())
        .bind(detail_id.to_string())
        .bind(direction.as_str())
        .bind(quantity.raw())
        .bind(Money4::ZERO.raw())
        .bind(&reverse_key)
        .bind(support::timestamp(chrono::Utc::now()))
        .bind(result.stock_flow_id.map(|id| id.to_string()))
        .bind(result.stock_cost_flow_id.map(|id| id.to_string()))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        reversed_count += 1;
    }

    Ok(reversed_count)
}
