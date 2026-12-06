#![cfg(feature = "postgres")]

use std::collections::HashMap;

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use jxc_application::{
    AppError, ExecuteStockBill, LedgerDirection, LedgerEntry, LedgerResult, StockBillRepository,
    validate_entry,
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
struct BillRow {
    id: Uuid,
    tenant_id: Uuid,
    bill_type: String,
    bill_no: String,
    bill_date: DateTime<Utc>,
    partner_id: Option<Uuid>,
    warehouse_id: Option<Uuid>,
    target_warehouse_id: Option<Uuid>,
    transit_warehouse_id: Option<Uuid>,
    status: String,
    source_bill_id: Option<Uuid>,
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

        let version = bill_version(bill.version)?;
        sqlx::query(
            "INSERT INTO stock_bills \
             (id,tenant_id,bill_type,bill_no,bill_date,partner_id,warehouse_id, \
              target_warehouse_id,transit_warehouse_id,status,source_bill_id,source_doc_no, \
              remark,reason,responsible_employee_id,version,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18)",
        )
        .bind(bill.id.as_uuid())
        .bind(bill.tenant_id.as_uuid())
        .bind(bill.bill_type.as_str())
        .bind(&bill.bill_no)
        .bind(bill.bill_date)
        .bind(bill.partner_id.map(|id| id.as_uuid()))
        .bind(bill.warehouse_id.map(|id| id.as_uuid()))
        .bind(bill.target_warehouse_id.map(|id| id.as_uuid()))
        .bind(bill.transit_warehouse_id.map(|id| id.as_uuid()))
        .bind(bill.status.as_str())
        .bind(bill.source_bill_id.map(|id| id.as_uuid()))
        .bind(&bill.source_doc_no)
        .bind(&bill.remark)
        .bind(&bill.reason)
        .bind(bill.responsible_employee_id.map(|id| id.as_uuid()))
        .bind(version)
        .bind(bill.created_at)
        .bind(bill.updated_at)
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
            let Some(&quantity) = requested.get(&line.id) else {
                continue;
            };
            if execution_exists(&mut tx, tenant_id, &command.idempotency_key, line.id).await? {
                continue;
            }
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
                occurred_at: executed_at,
            };
            let posted = post_bill_entry(&mut tx, &entry, bill.id, line.id).await?;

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
                  idempotency_key,executed_at) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
            )
            .bind(StockFlowId::new().as_uuid())
            .bind(tenant_id.as_uuid())
            .bind(bill.id.as_uuid())
            .bind(line.id.as_uuid())
            .bind(direction.as_str())
            .bind(quantity.to_decimal())
            .bind(posted.cost_amount.to_decimal())
            .bind(&command.idempotency_key)
            .bind(executed_at)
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
}

fn bill_version(version: i64) -> Result<i32, AppError> {
    i32::try_from(version).map_err(|_| AppError::validation("单据版本超出 PostgreSQL INTEGER 范围"))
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
          unit_price,amount,cost_price,cost_amount,source_detail_id,remark) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)",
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

async fn load_details(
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

fn map_bill(row: BillRow, details: Vec<StockBillDetail>) -> Result<StockBill, AppError> {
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
        bill_type: StockBillType::parse(&row.bill_type)?,
        bill_no: row.bill_no,
        bill_date: row.bill_date,
        partner_id: row.partner_id.map(Into::into),
        warehouse_id: row.warehouse_id.map(Into::into),
        target_warehouse_id: row.target_warehouse_id.map(Into::into),
        transit_warehouse_id: row.transit_warehouse_id.map(Into::into),
        status,
        source_bill_id: row.source_bill_id.map(Into::into),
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
            MovingAverageCosting::issue(
                balance,
                entry.quantity,
                entry.allow_negative_stock,
                Some(entry.unit_cost),
            )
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

    sqlx::query(
        "INSERT INTO stock_flows \
         (id,tenant_id,warehouse_id,sku_id,batch_no,direction,movement_type,qty,qty_after, \
          reference_type,reference_id,source_line_key,request_key,occurred_at,created_at, \
          bill_id,bill_detail_id) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$14,$15,$16)",
    )
    .bind(StockFlowId::new().as_uuid())
    .bind(entry.tenant_id.as_uuid())
    .bind(entry.warehouse_id.as_uuid())
    .bind(entry.sku_id.as_uuid())
    .bind(&entry.batch_no)
    .bind(entry.direction.as_str())
    .bind(&entry.movement_type)
    .bind(entry.quantity.to_decimal())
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

    sqlx::query(
        "INSERT INTO stock_cost_flows \
         (id,tenant_id,warehouse_id,sku_id,batch_no,direction,qty,unit_cost,amount,method, \
          is_estimated,reversed,occurred_at,created_at,bill_id,bill_detail_id) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,'moving_avg',$10,FALSE,$11,$11,$12,$13)",
    )
    .bind(StockCostFlowId::new().as_uuid())
    .bind(entry.tenant_id.as_uuid())
    .bind(entry.warehouse_id.as_uuid())
    .bind(entry.sku_id.as_uuid())
    .bind(&entry.batch_no)
    .bind(entry.direction.as_str())
    .bind(entry.quantity.to_decimal())
    .bind(movement.unit_cost.to_decimal())
    .bind(movement.amount.to_decimal())
    .bind(movement.estimated)
    .bind(entry.occurred_at)
    .bind(bill_id.as_uuid())
    .bind(bill_detail_id.as_uuid())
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
    })
}

struct LockedStock {
    stock_id: StockId,
    quantity: Qty4,
    reserved: Qty4,
    avg_cost: Price6,
    total_amount: Money4,
    version: i32,
}

async fn lock_stock(tx: &mut PgConnection, entry: &LedgerEntry) -> Result<LockedStock, InfraError> {
    let row = sqlx::query_as::<_, LockedStockRow>(
        "SELECT id,qty,reserved_qty,avg_cost,total_amount,version FROM stocks \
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
    }))
}
