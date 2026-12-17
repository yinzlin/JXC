#![cfg(feature = "postgres")]

use async_trait::async_trait;
use rust_decimal::Decimal;
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};

use jxc_application::{
    AppError, LedgerCostMovement, LedgerDirection, LedgerEntry, LedgerResult, StockLedger,
    validate_entry,
};
use jxc_domain::{
    BillDirection, CostBalance, CostLayer, CostMovement, CostingMethod, CostingMethodChangeKind,
    DomainError, FifoCosting, MONTH_END_REFERENCE_TYPE, Money4, MonthEndClosingId,
    MovingAverageCosting, Price6, Qty4, SkuId, SpecificCosting, StockCostFlowId, StockFlowId,
    StockId, TenantId,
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

    async fn post_month_end_adjustment(
        &self,
        entry: &LedgerEntry,
    ) -> Result<LedgerResult, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let result = post_month_end_adjustment_in_transaction(&mut tx, entry).await?;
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

pub(crate) async fn post_month_end_adjustment_in_transaction(
    tx: &mut PgConnection,
    entry: &LedgerEntry,
) -> Result<LedgerResult, AppError> {
    post_in_transaction_with_method(tx, entry, None, Some(CostingMethod::MonthlyAverage)).await
}

/// Method selection is read inside the posting transaction so it observes the
/// same committed state as the locked stock row. Priority: an approved SKU-level
/// change effective on/before the bill date (request overrides, cancel falls
/// back), then an approved tenant-level change, then the `system_settings`
/// baseline. Earlier bills keep their original method so history is never
/// recomputed. Unknown values fail closed to moving average.
async fn load_costing_method(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    sku_id: SkuId,
    on_date: chrono::NaiveDate,
) -> Result<CostingMethod, AppError> {
    let sku_change: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT change_kind,target_method FROM costing_method_changes \
         WHERE tenant_id=$1 AND sku_id=$2 AND status='approved' AND effective_date<=$3 \
         ORDER BY effective_date DESC, decided_at DESC, id DESC LIMIT 1",
    )
    .bind(tenant_id.as_uuid())
    .bind(sku_id.as_uuid())
    .bind(on_date)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    match sku_change {
        Some((kind, Some(method))) if kind == CostingMethodChangeKind::Request.as_str() => {
            if let Some(method) = CostingMethod::parse_setting(&method) {
                return Ok(method);
            }
        }
        _ => {}
    }
    let approved: Option<String> = sqlx::query_scalar(
        "SELECT target_method FROM costing_method_changes \
         WHERE tenant_id=$1 AND sku_id IS NULL AND change_kind='request' \
         AND status='approved' AND effective_date<=$2 \
         ORDER BY effective_date DESC, decided_at DESC, id DESC LIMIT 1",
    )
    .bind(tenant_id.as_uuid())
    .bind(on_date)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if let Some(method) = approved.as_deref().and_then(CostingMethod::parse_setting) {
        return Ok(method);
    }
    let value: Option<String> = sqlx::query_scalar(
        "SELECT s.value_json #>> '{}' FROM system_settings s \
         WHERE s.tenant_id=$1 AND s.setting_key=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(CostingMethod::SETTING_KEY)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(value
        .as_deref()
        .and_then(CostingMethod::parse_setting)
        .unwrap_or_default())
}

/// A layer's remaining quantity is its receipt quantity minus unreversed
/// outgoing cost flows referencing it. Reversing an issue marks those flows
/// reversed, restoring every consumed layer without mutating layer rows.
async fn load_cost_layers(
    tx: &mut PgConnection,
    entry: &LedgerEntry,
) -> Result<Vec<CostLayer>, AppError> {
    let rows: Vec<(uuid::Uuid, i64, Decimal, Decimal, Decimal)> = sqlx::query_as(
        "SELECT id,sequence,remaining_qty,unit_cost,remaining_amount \
           FROM ( \
             SELECT l.id,l.sequence,l.unit_cost, \
                    l.qty - COALESCE(SUM(CASE WHEN f.direction='out' AND f.reversed=FALSE \
                                         THEN f.qty ELSE 0 END),0) AS remaining_qty, \
                    l.amount - COALESCE(SUM(CASE WHEN f.direction='out' AND f.reversed=FALSE \
                                           THEN f.amount ELSE 0 END),0) AS remaining_amount \
               FROM cost_layers l \
               LEFT JOIN stock_cost_flows f \
                 ON f.tenant_id=l.tenant_id AND f.cost_layer_id=l.id \
              WHERE l.tenant_id=$1 AND l.warehouse_id=$2 AND l.sku_id=$3 AND l.batch_no=$4 \
                AND EXISTS (SELECT 1 FROM stock_cost_flows r \
                             WHERE r.tenant_id=l.tenant_id AND r.id=l.cost_flow_id \
                               AND r.reversed=FALSE) \
              GROUP BY l.id,l.sequence,l.unit_cost,l.qty,l.amount \
           ) t \
          WHERE remaining_qty > 0 ORDER BY sequence,id",
    )
    .bind(entry.tenant_id.as_uuid())
    .bind(entry.warehouse_id.as_uuid())
    .bind(entry.sku_id.as_uuid())
    .bind(&entry.batch_no)
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    rows.into_iter()
        .map(
            |(id, sequence, remaining_qty, unit_cost, remaining_amount)| {
                Ok(CostLayer {
                    id,
                    quantity: Qty4::from_decimal(remaining_qty)?,
                    unit_cost: Price6::from_decimal(unit_cost)?,
                    amount: Money4::from_decimal(remaining_amount)?,
                    sequence,
                })
            },
        )
        .collect::<Result<Vec<_>, DomainError>>()
        .map_err(AppError::from)
}

async fn next_layer_sequence(tx: &mut PgConnection, entry: &LedgerEntry) -> Result<i64, AppError> {
    let next: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(sequence),0)+1 FROM cost_layers \
         WHERE tenant_id=$1 AND warehouse_id=$2 AND sku_id=$3 AND batch_no=$4",
    )
    .bind(entry.tenant_id.as_uuid())
    .bind(entry.warehouse_id.as_uuid())
    .bind(entry.sku_id.as_uuid())
    .bind(&entry.batch_no)
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(next)
}

/// One cost-flow write produced by a posting. A layered issue produces one
/// per consumed layer; all other paths produce exactly one.
struct PostingMovement {
    movement: CostMovement,
    cost_layer_id: Option<uuid::Uuid>,
    created_layer: Option<CostLayer>,
}

impl PostingMovement {
    fn plain(movement: CostMovement) -> Self {
        Self {
            movement,
            cost_layer_id: None,
            created_layer: None,
        }
    }
}

async fn post_in_transaction_with_reversal(
    tx: &mut PgConnection,
    entry: &LedgerEntry,
    reverse_cost_amount: Option<Money4>,
) -> Result<LedgerResult, AppError> {
    post_in_transaction_with_method(tx, entry, reverse_cost_amount, None).await
}

async fn post_in_transaction_with_method(
    tx: &mut PgConnection,
    entry: &LedgerEntry,
    reverse_cost_amount: Option<Money4>,
    method_override: Option<CostingMethod>,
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

    let method = match method_override {
        Some(method) => method,
        None => {
            load_costing_method(
                tx,
                entry.tenant_id,
                entry.sku_id,
                entry.occurred_at.date_naive(),
            )
            .await?
        }
    };
    let layered = matches!(method, CostingMethod::Fifo | CostingMethod::Specific);

    let (next, mut postings): (CostBalance, Vec<PostingMovement>) = if let Some(original_amount) =
        reverse_cost_amount
    {
        // Reversals restore the exact historical amount on the aggregate
        // balance; layers are restored by un-reversing original cost flows.
        let direction = match entry.direction {
            LedgerDirection::In => BillDirection::In,
            LedgerDirection::Out => BillDirection::Out,
            LedgerDirection::Adjust => BillDirection::Adjust,
        };
        let (next, movement) = MovingAverageCosting::reverse_exact(
            balance,
            direction,
            entry.quantity,
            original_amount,
        )
        .map_err(AppError::from)?;
        (next, vec![PostingMovement::plain(movement)])
    } else {
        match entry.direction {
            LedgerDirection::In => {
                if layered {
                    let sequence = next_layer_sequence(tx, entry).await?;
                    let mut layers = load_cost_layers(tx, entry).await?;
                    let (layer, next_balance) = FifoCosting::receive(
                        &mut layers,
                        entry.quantity,
                        entry.unit_cost,
                        sequence,
                    )
                    .map_err(AppError::from)?;
                    let movement = CostMovement {
                        quantity: layer.quantity,
                        unit_cost: layer.unit_cost,
                        amount: layer.amount,
                        estimated: false,
                    };
                    (
                        next_balance,
                        vec![PostingMovement {
                            movement,
                            cost_layer_id: Some(layer.id),
                            created_layer: Some(layer),
                        }],
                    )
                } else {
                    let (next, movement) =
                        MovingAverageCosting::receive(balance, entry.quantity, entry.unit_cost)
                            .map_err(AppError::from)?;
                    (next, vec![PostingMovement::plain(movement)])
                }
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
                if layered {
                    if entry.cost_override.is_some() || entry.allow_negative_stock {
                        return Err(AppError::validation(
                            "分层计价出库不支持负库存或指定成本，请按实际成本层出库",
                        ));
                    }
                    let mut layers = load_cost_layers(tx, entry).await?;
                    if method == CostingMethod::Specific {
                        let layer_id = entry.cost_layer_id.ok_or_else(|| {
                            AppError::validation("个别计价出库必须指定存在的成本层")
                        })?;
                        let (consumption, next_balance) =
                            SpecificCosting::issue_at_layer(&mut layers, layer_id, entry.quantity)
                                .map_err(AppError::from)?;
                        (
                            next_balance,
                            vec![PostingMovement {
                                movement: CostMovement {
                                    quantity: consumption.quantity,
                                    unit_cost: consumption.unit_cost,
                                    amount: consumption.amount,
                                    estimated: false,
                                },
                                cost_layer_id: Some(consumption.layer_id),
                                created_layer: None,
                            }],
                        )
                    } else {
                        let (consumptions, next_balance) =
                            FifoCosting::issue(&mut layers, entry.quantity)
                                .map_err(AppError::from)?;
                        let postings = consumptions
                            .into_iter()
                            .map(|consumption| PostingMovement {
                                movement: CostMovement {
                                    quantity: consumption.quantity,
                                    unit_cost: consumption.unit_cost,
                                    amount: consumption.amount,
                                    estimated: false,
                                },
                                cost_layer_id: Some(consumption.layer_id),
                                created_layer: None,
                            })
                            .collect();
                        (next_balance, postings)
                    }
                } else if let Some(source_cost) = entry.cost_override {
                    let (next, movement) = MovingAverageCosting::issue_at_source_cost(
                        balance,
                        entry.quantity,
                        source_cost,
                    )
                    .map_err(AppError::from)?;
                    (next, vec![PostingMovement::plain(movement)])
                } else {
                    let (next, movement) = MovingAverageCosting::issue(
                        balance,
                        entry.quantity,
                        entry.allow_negative_stock,
                        Some(entry.unit_cost),
                    )
                    .map_err(AppError::from)?;
                    (next, vec![PostingMovement::plain(movement)])
                }
            }
            LedgerDirection::Adjust => {
                if layered {
                    return Err(AppError::validation(
                        "分层计价不支持直接成本调整，请通过出入库或月末结转处理成本差异",
                    ));
                }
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
                let mv = CostMovement {
                    quantity: Qty4::ZERO,
                    unit_cost: new_cost,
                    amount: delta,
                    estimated: false,
                };
                (next_balance, vec![PostingMovement::plain(mv)])
            }
        }
    };

    // Monthly issues are provisional until the month-end closing revalues them.
    if method == CostingMethod::MonthlyAverage
        && reverse_cost_amount.is_none()
        && entry.direction == LedgerDirection::Out
    {
        for posting in &mut postings {
            posting.movement.estimated = true;
        }
    }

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

    let movement_qty =
        Qty4::sum(postings.iter().map(|p| p.movement.quantity)).map_err(AppError::from)?;
    let movement_amount =
        Money4::sum(postings.iter().map(|p| p.movement.amount)).map_err(AppError::from)?;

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
    .bind(movement_qty.to_decimal())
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

    let closing_id = if entry.reference_type == MONTH_END_REFERENCE_TYPE {
        Some(
            entry
                .reference_id
                .parse::<MonthEndClosingId>()
                .map_err(|_| AppError::validation("月结调整流水的 closing_id 无效"))?,
        )
    } else {
        None
    };
    let mut first_cost_flow_id = None;
    for posting in &postings {
        let cost_flow_id = StockCostFlowId::new();
        if first_cost_flow_id.is_none() {
            first_cost_flow_id = Some(cost_flow_id);
        }
        sqlx::query(
            "INSERT INTO stock_cost_flows \
                 (id,tenant_id,warehouse_id,sku_id,batch_no,direction,qty,unit_cost,amount,method, \
                  is_estimated,reversed,occurred_at,created_at,bill_id,bill_detail_id, \
                  stock_flow_id,cost_layer_id,closing_id) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,FALSE,$12,$12,$13,$14,$15,$16,$17)",
        )
        .bind(cost_flow_id.as_uuid())
        .bind(entry.tenant_id.as_uuid())
        .bind(entry.warehouse_id.as_uuid())
        .bind(entry.sku_id.as_uuid())
        .bind(&entry.batch_no)
        .bind(entry.direction.as_str())
        .bind(posting.movement.quantity.to_decimal())
        .bind(posting.movement.unit_cost.to_decimal())
        .bind(posting.movement.amount.to_decimal())
        .bind(method.as_db_str())
        .bind(posting.movement.estimated)
        .bind(entry.occurred_at)
        .bind(entry.bill_id.map(|id| id.as_uuid()))
        .bind(entry.bill_detail_id.map(|id| id.as_uuid()))
        .bind(flow_id.as_uuid())
        .bind(posting.cost_layer_id)
        .bind(closing_id.map(|id| id.as_uuid()))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        if let Some(layer) = &posting.created_layer {
            sqlx::query(
                "INSERT INTO cost_layers \
                     (id,tenant_id,warehouse_id,sku_id,batch_no,sequence,qty,unit_cost, \
                      amount,cost_flow_id,created_at) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
            )
            .bind(layer.id)
            .bind(entry.tenant_id.as_uuid())
            .bind(entry.warehouse_id.as_uuid())
            .bind(entry.sku_id.as_uuid())
            .bind(&entry.batch_no)
            .bind(layer.sequence)
            .bind(layer.quantity.to_decimal())
            .bind(layer.unit_cost.to_decimal())
            .bind(layer.amount.to_decimal())
            .bind(cost_flow_id.as_uuid())
            .bind(entry.occurred_at)
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
    }

    let cost_unit_price = if postings.len() > 1 && movement_qty.raw() > 0 {
        Price6::from_amount_and_qty(movement_amount, movement_qty).map_err(AppError::from)?
    } else {
        postings
            .first()
            .map(|p| p.movement.unit_cost)
            .unwrap_or(Price6::ZERO)
    };

    Ok(LedgerResult {
        stock_id: stock.stock_id,
        quantity_after: next.quantity,
        amount_after: next.total_amount,
        avg_cost_after: next.avg_cost,
        cost_amount: movement_amount,
        cost_unit_price,
        cost_movements: postings
            .iter()
            .map(|posting| LedgerCostMovement {
                quantity: posting.movement.quantity,
                unit_cost: posting.movement.unit_cost,
                cost_layer_id: posting.cost_layer_id,
            })
            .collect(),
        replayed: false,
        stock_flow_id: Some(flow_id),
        stock_cost_flow_id: first_cost_flow_id,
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
            cost_movements: Vec::new(),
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
