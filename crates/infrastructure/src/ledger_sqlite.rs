#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use sqlx::{Row, SqlitePool};

use jxc_application::{
    AppError, LedgerDirection, LedgerEntry, LedgerResult, StockLedger, validate_entry,
};
use jxc_domain::*;

use crate::{error::InfraError, sqlite::support};

pub struct SqliteStockLedger {
    pool: SqlitePool,
}

impl SqliteStockLedger {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl StockLedger for SqliteStockLedger {
    async fn post(&self, entry: &LedgerEntry) -> Result<LedgerResult, AppError> {
        validate_entry(entry)?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let result = post_in_transaction(&mut tx, entry).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(result)
    }
}

pub(crate) async fn post_in_transaction(
    tx: &mut sqlx::SqliteConnection,
    entry: &LedgerEntry,
) -> Result<LedgerResult, AppError> {
    post_in_transaction_with_reversal(tx, entry, None).await
}

pub(crate) async fn post_reversal_in_transaction(
    tx: &mut sqlx::SqliteConnection,
    entry: &LedgerEntry,
    original_cost_amount: Money4,
) -> Result<LedgerResult, AppError> {
    post_in_transaction_with_reversal(tx, entry, Some(original_cost_amount)).await
}

async fn post_in_transaction_with_reversal(
    tx: &mut sqlx::SqliteConnection,
    entry: &LedgerEntry,
    reverse_cost_amount: Option<Money4>,
) -> Result<LedgerResult, AppError> {
    // Bill execution calls this function directly, so validation must live
    // inside the transactional path rather than only in StockLedger::post.
    validate_entry(entry)?;
    if let Some(existing) = sqlx::query(
        "SELECT id FROM stock_flows WHERE tenant_id=?1 AND reference_type=?2 \
             AND reference_id=?3 AND source_line_key=?4 AND direction=?5",
    )
    .bind(entry.tenant_id.to_string())
    .bind(&entry.reference_type)
    .bind(&entry.reference_id)
    .bind(&entry.source_line_key)
    .bind(entry.direction.as_str())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?
    {
        let flow_id: String = existing.try_get("id").map_err(InfraError::from)?;
        let row = sqlx::query(
            "SELECT s.id AS stock_id, s.qty, s.total_amount, s.avg_cost, f.qty AS flow_qty \
                 FROM stock_flows f JOIN stocks s ON s.tenant_id=f.tenant_id \
                   AND s.warehouse_id=f.warehouse_id AND s.sku_id=f.sku_id \
                   AND s.batch_no=f.batch_no \
                 WHERE f.id=?1",
        )
        .bind(flow_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        return Ok(LedgerResult {
            stock_id: parse_uuid(&row, "stock_id")?.into(),

            quantity_after: Qty4::from_raw(row.try_get("qty").map_err(InfraError::from)?),
            amount_after: Money4::from_raw(row.try_get("total_amount").map_err(InfraError::from)?),
            avg_cost_after: Price6::from_raw(row.try_get("avg_cost").map_err(InfraError::from)?),
            cost_amount: Money4::ZERO,
            cost_unit_price: Price6::ZERO,
            replayed: true,
            stock_flow_id: None,
            stock_cost_flow_id: None,
        });
    }

    // Validate that the SKU belongs to this tenant and is not a service.
    let goods_flags = sqlx::query(
        "SELECT g.track_inventory, g.is_service FROM skus s \
             JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id \
             WHERE s.tenant_id=?1 AND s.id=?2",
    )
    .bind(entry.tenant_id.to_string())
    .bind(entry.sku_id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?
    .ok_or_else(|| AppError::from(DomainError::not_found("SKU 不存在")))?;
    let track_inventory: i64 = goods_flags
        .try_get("track_inventory")
        .map_err(InfraError::from)?;
    let is_service: i64 = goods_flags
        .try_get("is_service")
        .map_err(InfraError::from)?;
    if track_inventory == 0 || is_service == 1 {
        return Err(AppError::from(DomainError::validation(
            "服务类或不跟踪库存的商品不能记账",
        )));
    }

    // Freeze strategy: an open count bill (submitted/approved/executing)
    // locks its snapshot rows. Only the freezing bill itself may post
    // against them; every other movement fails with a conflict so the
    // book quantity cannot drift between snapshot and difference posting.
    let frozen: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM stock_bills b \
             JOIN stock_bill_details d ON d.tenant_id=b.tenant_id AND d.bill_id=b.id \
             WHERE b.tenant_id=?1 AND b.bill_type='check' \
               AND b.status IN ('submitted','approved','executing') \
               AND b.warehouse_id=?2 AND d.sku_id=?3 AND d.batch_no=?4 \
               AND COALESCE((SELECT json_extract(s.value_json,'$') FROM system_settings s \
                 WHERE s.tenant_id=?1 AND s.setting_key='inventory.check.freeze_mode'),'strict')='strict' \
               AND (?5 IS NULL OR b.id<>?5) LIMIT 1",
    )
    .bind(entry.tenant_id.to_string())
    .bind(entry.warehouse_id.to_string())
    .bind(entry.sku_id.to_string())
    .bind(&entry.batch_no)
    .bind(entry.bill_id.map(|id| id.to_string()))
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
             VALUES (?1,?2,?3,?4,?5,?6,0,0,0,0,0,?7,?7) \
             ON CONFLICT (tenant_id,warehouse_id,sku_id,batch_no) DO NOTHING",
    )
    .bind(StockId::new().to_string())
    .bind(entry.tenant_id.to_string())
    .bind(entry.warehouse_id.to_string())
    .bind(entry.sku_id.to_string())
    .bind(&entry.batch_no)
    .bind(entry.expire_date)
    .bind(support::timestamp(entry.occurred_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    let row = sqlx::query(
        "SELECT id,qty,reserved_qty,avg_cost,total_amount,version,expire_date FROM stocks \
             WHERE tenant_id=?1 AND warehouse_id=?2 AND sku_id=?3 AND batch_no=?4",
    )
    .bind(entry.tenant_id.to_string())
    .bind(entry.warehouse_id.to_string())
    .bind(entry.sku_id.to_string())
    .bind(&entry.batch_no)
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let stock_id = StockId::from(parse_uuid(&row, "id")?);
    let quantity = Qty4::from_raw(row.try_get::<i64, _>("qty").map_err(InfraError::from)?);
    let reserved = Qty4::from_raw(
        row.try_get::<i64, _>("reserved_qty")
            .map_err(InfraError::from)?,
    );
    let avg_cost = Price6::from_raw(row.try_get("avg_cost").map_err(InfraError::from)?);
    let total_amount = Money4::from_raw(row.try_get("total_amount").map_err(InfraError::from)?);
    let version: i64 = row.try_get("version").map_err(InfraError::from)?;
    let balance = CostBalance::new(quantity, total_amount, avg_cost);
    let balance = CostBalance { version, ..balance };

    let old_qty = quantity;
    let old_total = total_amount;

    let (next, movement) = if let Some(original_amount) = reverse_cost_amount {
        post_exact_reversal(balance, entry, original_amount)?
    } else {
        match entry.direction {
            LedgerDirection::In => {
                MovingAverageCosting::receive(balance, entry.quantity, entry.unit_cost)
            }
            LedgerDirection::Out => {
                // Expiry gate: expired batches are blocked by default; only an
                // authorized release (audited at the service layer) may issue.
                let expire_date: Option<chrono::NaiveDate> =
                    row.try_get("expire_date").map_err(InfraError::from)?;
                if !entry.expired_release
                    && expire_date.is_some_and(|date| date < entry.occurred_at.date_naive())
                {
                    return Err(AppError::validation(format!(
                        "批次 {} 已于 {} 过期，需授权放行后才能出库",
                        if entry.batch_no.is_empty() {
                            "无批次".to_string()
                        } else {
                            entry.batch_no.clone()
                        },
                        expire_date.expect("checked above")
                    )));
                }
                let released = entry.released_reserved_quantity;
                if released.raw() < 0 || released > reserved {
                    return Err(AppError::conflict("待释放的预占数量超过库存预占汇总"));
                }
                let available = quantity
                    .checked_sub(reserved.checked_sub(released)?)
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
                // are replaced directly by the target values carried on the entry.
                // flow qty is zero; cost_flow.amount records the delta.
                if old_qty.raw() <= 0 {
                    return Err(AppError::validation("零库存或负库存批次不能进行成本调整"));
                }
                let new_cost = entry.unit_cost;
                new_cost.require_non_negative()?;
                let new_total = Money4::from_qty_and_price(old_qty, new_cost)?;
                let next_balance = CostBalance::new(old_qty, new_total, new_cost);
                let delta = new_total.checked_sub(old_total)?;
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
        "UPDATE stocks SET qty=?5,avg_cost=?6,total_amount=?7,version=version+1, \
                 reserved_qty=reserved_qty-?10, \
                 expire_date=COALESCE(expire_date,?8),updated_at=?9 \
             WHERE tenant_id=?1 AND id=?2 AND version=?3 AND warehouse_id=?4",
    )
    .bind(entry.tenant_id.to_string())
    .bind(stock_id.to_string())
    .bind(version)
    .bind(entry.warehouse_id.to_string())
    .bind(next.quantity.raw())
    .bind(next.avg_cost.raw())
    .bind(next.total_amount.raw())
    .bind(entry.expire_date)
    .bind(support::timestamp(entry.occurred_at))
    .bind(entry.released_reserved_quantity.raw())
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
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?14,?15,?16)",
    )
    .bind(flow_id.to_string())
    .bind(entry.tenant_id.to_string())
    .bind(entry.warehouse_id.to_string())
    .bind(entry.sku_id.to_string())
    .bind(&entry.batch_no)
    .bind(entry.direction.as_str())
    .bind(&entry.movement_type)
    .bind(movement.quantity.raw())
    .bind(next.quantity.raw())
    .bind(&entry.reference_type)
    .bind(&entry.reference_id)
    .bind(&entry.source_line_key)
    .bind(&entry.request_key)
    .bind(support::timestamp(entry.occurred_at))
    .bind(entry.bill_id.map(|id| id.to_string()))
    .bind(entry.bill_detail_id.map(|id| id.to_string()))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    let cost_flow_id = StockCostFlowId::new();
    sqlx::query(
        "INSERT INTO stock_cost_flows \
             (id,tenant_id,warehouse_id,sku_id,batch_no,direction,qty,unit_cost,amount,method, \
              is_estimated,reversed,occurred_at,created_at,bill_id,bill_detail_id,stock_flow_id) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'moving_avg',?10,0,?11,?11,?12,?13,?14)",
    )
    .bind(cost_flow_id.to_string())
    .bind(entry.tenant_id.to_string())
    .bind(entry.warehouse_id.to_string())
    .bind(entry.sku_id.to_string())
    .bind(&entry.batch_no)
    .bind(entry.direction.as_str())
    .bind(movement.quantity.raw())
    .bind(movement.unit_cost.raw())
    .bind(movement.amount.raw())
    .bind(i64::from(movement.estimated))
    .bind(support::timestamp(entry.occurred_at))
    .bind(entry.bill_id.map(|id| id.to_string()))
    .bind(entry.bill_detail_id.map(|id| id.to_string()))
    .bind(flow_id.to_string())
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    Ok(LedgerResult {
        stock_id,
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

fn post_exact_reversal(
    balance: CostBalance,
    entry: &LedgerEntry,
    original_amount: Money4,
) -> Result<(CostBalance, CostMovement), AppError> {
    let reverse_direction = match entry.direction {
        LedgerDirection::In => BillDirection::In,
        LedgerDirection::Out => BillDirection::Out,
        LedgerDirection::Adjust => BillDirection::Adjust,
    };
    MovingAverageCosting::reverse_exact(balance, reverse_direction, entry.quantity, original_amount)
        .map_err(AppError::from)
}

fn parse_uuid(row: &sqlx::sqlite::SqliteRow, name: &str) -> Result<uuid::Uuid, InfraError> {
    let value: String = row.try_get(name)?;
    value
        .parse()
        .map_err(|error| InfraError::message(format!("无效 UUID `{value}`: {error}")))
}
