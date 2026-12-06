#![cfg(feature = "sqlite")]

use std::collections::HashMap;

use async_trait::async_trait;
use sqlx::{Row, SqlitePool};

use jxc_application::{
    AppError, ExecuteStockBill, LedgerDirection, LedgerEntry, StockBillRepository,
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
        sqlx::query(
            "INSERT INTO stock_bills \
             (id,tenant_id,bill_type,bill_no,bill_date,partner_id,warehouse_id, \
              target_warehouse_id,transit_warehouse_id,status,source_bill_id,source_doc_no, \
              remark,reason,responsible_employee_id,version,created_at,updated_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)",
        )
        .bind(bill.id.to_string())
        .bind(bill.tenant_id.to_string())
        .bind(bill.bill_type.as_str())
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
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        for line in &bill.details {
            insert_detail(&mut tx, bill, line).await?;
        }
        tx.commit().await.map_err(InfraError::from)?;
        Ok(bill.clone())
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

        if !matches!(
            bill.status,
            StockBillStatus::Approved | StockBillStatus::Executing
        ) {
            return Err(AppError::from(DomainError::InvalidState {
                actual: bill.status.as_str().into(),
                expected: "approved 或 executing".into(),
            }));
        }

        let requested: HashMap<StockBillDetailId, Qty4> = if command.lines.is_empty() {
            bill.details
                .iter()
                .map(|line| (line.id, line.remaining_quantity().unwrap_or(Qty4::ZERO)))
                .filter(|(_, qty)| qty.raw() > 0)
                .collect()
        } else {
            command
                .lines
                .iter()
                .map(|line| (line.detail_id, line.quantity))
                .collect()
        };
        if requested.is_empty() {
            return Err(AppError::validation("没有可执行的剩余数量"));
        }

        let direction = match bill.bill_type.direction() {
            BillDirection::In => LedgerDirection::In,
            BillDirection::Out => LedgerDirection::Out,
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
            let Some(&quantity) = requested.get(&line.id) else {
                continue;
            };
            if quantity.raw() <= 0 || quantity > line.remaining_quantity()? {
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
                quantity,
                unit_cost: line.unit_price.unwrap_or(Price6::ZERO),
                allow_negative_stock: false,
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
            line.record_execution(quantity)?;
            line.cost_price = Some(Price6::from_amount_and_qty(
                line.cost_amount.unwrap_or(Money4::ZERO),
                line.executed_quantity,
            )?);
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
                  idempotency_key,executed_at) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            )
            .bind(StockFlowId::new().to_string())
            .bind(tenant_id.to_string())
            .bind(bill.id.to_string())
            .bind(line.id.to_string())
            .bind(direction.as_str())
            .bind(quantity.raw())
            .bind(posted.cost_amount.raw())
            .bind(&command.idempotency_key)
            .bind(support::timestamp(bill.updated_at))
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
          unit_price,amount,cost_price,cost_amount,source_detail_id,remark) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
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
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn load_details_tx(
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

fn map_bill(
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
    let bill_type = StockBillType::parse(&support::text(row, "bill_type")?)?;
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
