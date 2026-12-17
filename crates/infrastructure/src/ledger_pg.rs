#![cfg(feature = "postgres")]

use async_trait::async_trait;
use rust_decimal::Decimal;
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};

use jxc_application::{
    AppError, LedgerDirection, LedgerEntry, LedgerResult, StockLedger, validate_entry,
};
use jxc_domain::{
    BillDirection, CostBalance, DomainError, Money4, MovingAverageCosting, Price6, Qty4,
    StockCostFlowId, StockFlowId, StockId,
};

use crate::error::InfraError;

pub struct PgStockLedger {
    pool: PgPool,
}

impl PgStockLedger {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl StockLedger for PgStockLedger {
    async fn post(&self, entry: &LedgerEntry) -> Result<LedgerResult, AppError> {
        validate_entry(entry)?;
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let result = post_in_transaction(&mut tx, entry).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(result)
    }
}

pub(crate) async fn post_in_transaction(
    tx: &mut PgConnection,
    entry: &LedgerEntry,
) -> Result<LedgerResult, AppError> {
    post_in_transaction_with_reversal(tx, entry, None).await
}

pub(crate) async fn post_reversal_in_transaction(
    tx: &mut PgConnection,
    entry: &LedgerEntry,
    original_cost_amount: Money4,
) -> Result<LedgerResult, AppError> {
    post_in_transaction_with_reversal(tx, entry, Some(original_cost_amount)).await
}

async fn post_in_transaction_with_reversal(
    tx: &mut PgConnection,
    entry: &LedgerEntry,
    reverse_cost_amount: Option<Money4>,
) -> Result<LedgerResult, AppError> {
    if let Some(replayed) = find_replay(tx, entry).await? {
        return Ok(replayed);
    }

    let goods_flags = sqlx::query(
        "SELECT g.track_inventory, g.is_service FROM skus s \
             JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id \
             WHERE s.tenant_id=$1 AND s.id=$2",
    )
    .bind(entry.tenant_id.as_uuid())
    .bind(entry.sku_id.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?
    .ok_or_else(|| AppError::from(DomainError::not_found("SKU 不存在")))?;
    let track_inventory: bool = goods_flags
        .try_get("track_inventory")
        .map_err(InfraError::from)?;
    let is_service: bool = goods_flags
        .try_get("is_service")
        .map_err(InfraError::from)?;
    if !track_inventory || is_service {
        return Err(AppError::from(DomainError::validation(
            "服务类或不跟踪库存的商品不能记账",
        )));
    }

    // Freeze strategy: an open count bill locks its snapshot rows; only the
    // freezing bill itself may post until it closes or voids.
    let frozen: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM stock_bills b \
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

    // A concurrent retry may have committed the source flow while this
    // transaction was waiting for the stock row.
    if let Some(replayed) = find_replay(tx, entry).await? {
        return Ok(replayed);
    }

    let quantity = stock.quantity;
    let balance = CostBalance {
        quantity,
        total_amount: stock.total_amount,
        avg_cost: stock.avg_cost,
        version: i64::from(stock.version),
    };

    let (next, movement) = if let Some(original_amount) = reverse_cost_amount {
        let direction = match entry.direction {
            LedgerDirection::In => BillDirection::In,
            LedgerDirection::Out => BillDirection::Out,
            LedgerDirection::Adjust => BillDirection::Adjust,
        };
        MovingAverageCosting::reverse_exact(balance, direction, entry.quantity, original_amount)
            .map_err(AppError::from)?
    } else {
        match entry.direction {
            LedgerDirection::In => {
                MovingAverageCosting::receive(balance, entry.quantity, entry.unit_cost)
            }
            LedgerDirection::Out => {
                // Expiry gate: expired batches are blocked unless explicitly
                // released through an audited bill execution.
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
                let released = entry.released_reserved_quantity;
                if released.raw() < 0 || released > stock.reserved {
                    return Err(AppError::conflict("待释放的预占数量超过库存预占汇总"));
                }
                let available = quantity
                    .checked_sub(stock.reserved.checked_sub(released)?)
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
                // Cost adjustment: quantity stays the same, avg_cost / total_amount
                // are replaced directly by the target values.
                if quantity.raw() <= 0 {
                    return Err(AppError::validation("零库存或负库存批次不能进行成本调整"));
                }
                let new_cost = entry.unit_cost;
                new_cost.require_non_negative()?;
                let new_total = Money4::from_qty_and_price(quantity, new_cost)?;
                let next_balance = CostBalance::new(quantity, new_total, new_cost);
                let delta = new_total.checked_sub(balance.total_amount)?;
                let mv = jxc_domain::costing::CostMovement {
                    quantity: Qty4::ZERO,
                    unit_cost: new_cost,
                    amount: delta,
                    estimated: false,
                };
                Ok((next_balance, mv))
            }
        }
        .map_err(AppError::from)?
    };

    let updated = sqlx::query(
        "UPDATE stocks SET qty=$5,avg_cost=$6,total_amount=$7,version=version+1, \
                 reserved_qty=reserved_qty-$10, \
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
    .bind(entry.released_reserved_quantity.to_decimal())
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
    .bind(movement.quantity.to_decimal())
    .bind(next.quantity.to_decimal())
    .bind(&entry.reference_type)
    .bind(&entry.reference_id)
    .bind(&entry.source_line_key)
    .bind(&entry.request_key)
    .bind(entry.occurred_at)
    .bind(entry.bill_id.map(|id| id.as_uuid()))
    .bind(entry.bill_detail_id.map(|id| id.as_uuid()))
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
    .bind(movement.quantity.to_decimal())
    .bind(movement.unit_cost.to_decimal())
    .bind(movement.amount.to_decimal())
    .bind(movement.estimated)
    .bind(entry.occurred_at)
    .bind(entry.bill_id.map(|id| id.as_uuid()))
    .bind(entry.bill_detail_id.map(|id| id.as_uuid()))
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
    expire_date: Option<chrono::NaiveDate>,
}

async fn find_replay(
    tx: &mut PgConnection,
    entry: &LedgerEntry,
) -> Result<Option<LedgerResult>, InfraError> {
    let row = sqlx::query(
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

    row.map(|row| {
        Ok(LedgerResult {
            stock_id: row.try_get::<uuid::Uuid, _>("stock_id")?.into(),
            quantity_after: read_qty(&row, "qty")?,
            amount_after: read_money(&row, "total_amount")?,
            avg_cost_after: read_price(&row, "avg_cost")?,
            cost_amount: Money4::ZERO,
            cost_unit_price: Price6::ZERO,
            replayed: true,
            stock_flow_id: None,
            stock_cost_flow_id: None,
        })
    })
    .transpose()
}

async fn lock_stock(tx: &mut PgConnection, entry: &LedgerEntry) -> Result<LockedStock, InfraError> {
    let row = sqlx::query(
        "SELECT id,qty,reserved_qty,avg_cost,total_amount,version,expire_date FROM stocks \
         WHERE tenant_id=$1 AND warehouse_id=$2 AND sku_id=$3 AND batch_no=$4 \
         FOR UPDATE",
    )
    .bind(entry.tenant_id.as_uuid())
    .bind(entry.warehouse_id.as_uuid())
    .bind(entry.sku_id.as_uuid())
    .bind(&entry.batch_no)
    .fetch_one(&mut *tx)
    .await?;

    Ok(LockedStock {
        stock_id: row.try_get::<uuid::Uuid, _>("id")?.into(),
        quantity: read_qty(&row, "qty")?,
        reserved: read_qty(&row, "reserved_qty")?,
        avg_cost: read_price(&row, "avg_cost")?,
        total_amount: read_money(&row, "total_amount")?,
        version: row.try_get("version")?,
        expire_date: row.try_get("expire_date")?,
    })
}

fn read_decimal(row: &PgRow, column: &str) -> Result<Decimal, InfraError> {
    Ok(row.try_get::<Decimal, _>(column)?)
}

fn read_qty(row: &PgRow, column: &str) -> Result<Qty4, InfraError> {
    Ok(Qty4::from_decimal(read_decimal(row, column)?)?)
}

fn read_money(row: &PgRow, column: &str) -> Result<Money4, InfraError> {
    Ok(Money4::from_decimal(read_decimal(row, column)?)?)
}

fn read_price(row: &PgRow, column: &str) -> Result<Price6, InfraError> {
    Ok(Price6::from_decimal(read_decimal(row, column)?)?)
}
