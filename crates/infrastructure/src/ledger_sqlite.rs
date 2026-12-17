#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use sqlx::{Row, SqlitePool};

use jxc_application::{
    AppError, LedgerCostMovement, LedgerDirection, LedgerEntry, LedgerResult, StockLedger,
    validate_entry,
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

    async fn post_month_end_adjustment(
        &self,
        entry: &LedgerEntry,
    ) -> Result<LedgerResult, AppError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(InfraError::from)?;
        let result = post_month_end_adjustment_in_transaction(&mut tx, entry).await?;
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

pub(crate) async fn post_month_end_adjustment_in_transaction(
    tx: &mut sqlx::SqliteConnection,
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
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    sku_id: SkuId,
    on_date: chrono::NaiveDate,
) -> Result<CostingMethod, AppError> {
    let date = on_date.format("%Y-%m-%d").to_string();
    // 1. SKU 级：最近已批准变更，request 命中即返回目标方法，cancel 回退租户级。
    let sku_change: Option<(String, Option<String>)> =
        sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT change_kind,target_method FROM costing_method_changes \
             WHERE tenant_id=?1 AND sku_id=?2 AND status='approved' AND effective_date<=?3 \
             ORDER BY effective_date DESC, decided_at DESC, id DESC LIMIT 1",
        )
        .bind(tenant_id.to_string())
        .bind(sku_id.as_uuid().to_string())
        .bind(&date)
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
    // 2. 租户级：最近已批准 request。
    let approved: Option<String> = sqlx::query_scalar(
        "SELECT target_method FROM costing_method_changes \
         WHERE tenant_id=?1 AND sku_id IS NULL AND change_kind='request' \
         AND status='approved' AND effective_date<=?2 \
         ORDER BY effective_date DESC, decided_at DESC, id DESC LIMIT 1",
    )
    .bind(tenant_id.to_string())
    .bind(&date)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if let Some(method) = approved.as_deref().and_then(CostingMethod::parse_setting) {
        return Ok(method);
    }
    // 3. 基线设置。
    let value: Option<String> = sqlx::query_scalar(
        "SELECT json_extract(value_json,'$') FROM system_settings \
         WHERE tenant_id=?1 AND setting_key=?2",
    )
    .bind(tenant_id.to_string())
    .bind(CostingMethod::SETTING_KEY)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(value
        .as_deref()
        .and_then(CostingMethod::parse_setting)
        .unwrap_or_default())
}

/// Remaining layer quantity is the receipt quantity minus every unreversed
/// outgoing cost flow that references the layer. Reversing an original issue
/// marks those flows reversed, which restores the layer without any extra
/// layer mutation in the reversal path.
async fn load_cost_layers(
    tx: &mut sqlx::SqliteConnection,
    entry: &LedgerEntry,
) -> Result<Vec<CostLayer>, AppError> {
    let rows: Vec<(String, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT id, sequence, remaining_qty, unit_cost, remaining_amount \
           FROM ( \
             SELECT l.id, l.sequence, l.unit_cost, \
                    l.qty - COALESCE(SUM(CASE WHEN f.direction='out' AND f.reversed=0 \
                                         THEN f.qty ELSE 0 END),0) AS remaining_qty, \
                    l.amount - COALESCE(SUM(CASE WHEN f.direction='out' AND f.reversed=0 \
                                           THEN f.amount ELSE 0 END),0) AS remaining_amount \
               FROM cost_layers l \
               LEFT JOIN stock_cost_flows f \
                 ON f.tenant_id=l.tenant_id AND f.cost_layer_id=l.id \
              WHERE l.tenant_id=?1 AND l.warehouse_id=?2 AND l.sku_id=?3 AND l.batch_no=?4 \
                AND EXISTS (SELECT 1 FROM stock_cost_flows r \
                             WHERE r.tenant_id=l.tenant_id AND r.id=l.cost_flow_id \
                               AND r.reversed=0) \
              GROUP BY l.id \
           ) \
          WHERE remaining_qty > 0 ORDER BY sequence, id",
    )
    .bind(entry.tenant_id.to_string())
    .bind(entry.warehouse_id.to_string())
    .bind(entry.sku_id.to_string())
    .bind(&entry.batch_no)
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    rows.into_iter()
        .map(
            |(id, sequence, remaining_qty, unit_cost, remaining_amount)| {
                Ok(CostLayer {
                    id: parse_uuid_value(&id)?,
                    quantity: Qty4::from_raw(remaining_qty),
                    unit_cost: Price6::from_raw(unit_cost),
                    amount: Money4::from_raw(remaining_amount),
                    sequence,
                })
            },
        )
        .collect()
}

async fn next_layer_sequence(
    tx: &mut sqlx::SqliteConnection,
    entry: &LedgerEntry,
) -> Result<i64, AppError> {
    let next: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(sequence),0)+1 FROM cost_layers \
         WHERE tenant_id=?1 AND warehouse_id=?2 AND sku_id=?3 AND batch_no=?4",
    )
    .bind(entry.tenant_id.to_string())
    .bind(entry.warehouse_id.to_string())
    .bind(entry.sku_id.to_string())
    .bind(&entry.batch_no)
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(next)
}

/// One cost-flow write produced by a posting. Layer-based issues may produce
/// several of these; moving-average, adjustment and reversal produce one.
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
    tx: &mut sqlx::SqliteConnection,
    entry: &LedgerEntry,
    reverse_cost_amount: Option<Money4>,
) -> Result<LedgerResult, AppError> {
    post_in_transaction_with_method(tx, entry, reverse_cost_amount, None).await
}

async fn post_in_transaction_with_method(
    tx: &mut sqlx::SqliteConnection,
    entry: &LedgerEntry,
    reverse_cost_amount: Option<Money4>,
    method_override: Option<CostingMethod>,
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
            cost_movements: Vec::new(),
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
        // Reversals always restore the exact historical amount. Layer
        // state is restored separately by un-reversing the original cost
        // flows, so no layer mutation is needed here.
        let (next, movement) = post_exact_reversal(balance, entry, original_amount)?;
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
                if layered {
                    // Layer valuation has no estimated-cost fallback and no
                    // negative-stock path; both must fail closed.
                    if entry.cost_override.is_some() || entry.allow_negative_stock {
                        return Err(AppError::validation(
                            "分层计价出库不支持负库存或指定成本，请按实际成本层出库",
                        ));
                    }
                    let mut layers = load_cost_layers(tx, entry).await?;
                    if method == CostingMethod::Specific {
                        // Specific costing never guesses: an explicit, still
                        // available layer id is mandatory.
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
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?14,?15,?16)",
    )
    .bind(flow_id.to_string())
    .bind(entry.tenant_id.to_string())
    .bind(entry.warehouse_id.to_string())
    .bind(entry.sku_id.to_string())
    .bind(&entry.batch_no)
    .bind(entry.direction.as_str())
    .bind(&entry.movement_type)
    .bind(movement_qty.raw())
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
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,0,?12,?12,?13,?14,?15,?16,?17)",
        )
        .bind(cost_flow_id.to_string())
        .bind(entry.tenant_id.to_string())
        .bind(entry.warehouse_id.to_string())
        .bind(entry.sku_id.to_string())
        .bind(&entry.batch_no)
        .bind(entry.direction.as_str())
        .bind(posting.movement.quantity.raw())
        .bind(posting.movement.unit_cost.raw())
        .bind(posting.movement.amount.raw())
        .bind(method.as_db_str())
        .bind(i64::from(posting.movement.estimated))
        .bind(support::timestamp(entry.occurred_at))
        .bind(entry.bill_id.map(|id| id.to_string()))
        .bind(entry.bill_detail_id.map(|id| id.to_string()))
        .bind(flow_id.to_string())
        .bind(posting.cost_layer_id.map(|id| id.to_string()))
        .bind(closing_id.map(|id| id.to_string()))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;

        if let Some(layer) = &posting.created_layer {
            sqlx::query(
                "INSERT INTO cost_layers \
                     (id,tenant_id,warehouse_id,sku_id,batch_no,sequence,qty,unit_cost, \
                      amount,cost_flow_id,created_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            )
            .bind(layer.id.to_string())
            .bind(entry.tenant_id.to_string())
            .bind(entry.warehouse_id.to_string())
            .bind(entry.sku_id.to_string())
            .bind(&entry.batch_no)
            .bind(layer.sequence)
            .bind(layer.quantity.raw())
            .bind(layer.unit_cost.raw())
            .bind(layer.amount.raw())
            .bind(cost_flow_id.to_string())
            .bind(support::timestamp(entry.occurred_at))
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
    }

    // A multi-layer issue is valued by the weighted average of its layer
    // consumptions; single-posting paths keep their original unit cost so
    // existing moving-average and reversal results stay byte-identical.
    let cost_unit_price = if postings.len() > 1 && movement_qty.raw() > 0 {
        Price6::from_amount_and_qty(movement_amount, movement_qty).map_err(AppError::from)?
    } else {
        postings
            .first()
            .map(|p| p.movement.unit_cost)
            .unwrap_or(Price6::ZERO)
    };

    Ok(LedgerResult {
        stock_id,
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
    parse_uuid_value(&value)
}

fn parse_uuid_value(value: &str) -> Result<uuid::Uuid, InfraError> {
    value
        .parse()
        .map_err(|error| InfraError::message(format!("无效 UUID `{value}`: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jxc_application::Migrator;

    async fn fixture() -> (sqlx::SqlitePool, TenantId, WarehouseId, SkuId) {
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .in_memory(true)
            .foreign_keys(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        crate::SqliteMigrator(pool.clone()).migrate().await.unwrap();
        let tenant = TenantId::new();
        let unit = UnitId::new();
        let goods = Goods::new(
            tenant,
            "G-LAYER-TEST",
            "分层商品",
            None,
            "个",
            None,
            GoodsFlags::default(),
        )
        .unwrap();
        let warehouse = Warehouse::new(tenant, "W-LAYER".into(), "分层仓".into(), None).unwrap();
        let sku = Sku::new(
            tenant,
            goods.id,
            "SKU-LAYER",
            "个",
            Rate6::from_raw(1_000_000),
            None,
            None,
        )
        .unwrap();
        sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'分层测试')")
            .bind(tenant.to_string())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO units (id,tenant_id,name) VALUES (?1,?2,'个')")
            .bind(unit.to_string())
            .bind(tenant.to_string())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO goods (id,tenant_id,goods_code,name,base_unit_id) \
             VALUES (?1,?2,'G-LAYER-TEST','分层商品',?3)",
        )
        .bind(goods.id.to_string())
        .bind(tenant.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,'W-LAYER','分层仓')",
        )
        .bind(warehouse.id.to_string())
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate) \
             VALUES (?1,?2,?3,'SKU-LAYER',?4,1000000)",
        )
        .bind(sku.id.to_string())
        .bind(tenant.to_string())
        .bind(goods.id.to_string())
        .bind(unit.to_string())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO system_settings (id,tenant_id,setting_key,value_json) \
             VALUES ('44444444-4444-7444-8444-444444444444',?1,'inventory.costing_method','\"fifo\"')",
        )
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
        (pool, tenant, warehouse.id, sku.id)
    }

    fn entry(
        tenant: TenantId,
        warehouse: WarehouseId,
        sku: SkuId,
        direction: LedgerDirection,
        qty: &str,
        cost: &str,
        line: &str,
    ) -> LedgerEntry {
        LedgerEntry {
            tenant_id: tenant,
            warehouse_id: warehouse,
            sku_id: sku,
            batch_no: String::new(),
            expire_date: None,
            direction,
            movement_type: "test".into(),
            quantity: qty.parse().unwrap(),
            unit_cost: cost.parse().unwrap(),
            cost_override: None,
            cost_layer_id: None,
            allow_negative_stock: false,
            expired_release: false,
            released_reserved_quantity: Qty4::ZERO,
            reference_type: "layer_test".into(),
            reference_id: "bill-layer-1".into(),
            bill_id: None,
            bill_detail_id: None,
            source_line_key: line.into(),
            request_key: format!("request-{line}"),
            occurred_at: chrono::Utc::now(),
        }
    }

    async fn post(pool: &sqlx::SqlitePool, entry: &LedgerEntry) -> LedgerResult {
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let result = post_in_transaction(&mut tx, entry).await.unwrap();
        tx.commit().await.unwrap();
        result
    }

    #[tokio::test]
    async fn reversing_a_layered_issue_restores_consumed_layers() {
        let (pool, tenant, warehouse, sku) = fixture().await;
        post(
            &pool,
            &entry(
                tenant,
                warehouse,
                sku,
                LedgerDirection::In,
                "10",
                "2",
                "in-1",
            ),
        )
        .await;
        post(
            &pool,
            &entry(
                tenant,
                warehouse,
                sku,
                LedgerDirection::In,
                "10",
                "4",
                "in-2",
            ),
        )
        .await;
        let issued = post(
            &pool,
            &entry(
                tenant,
                warehouse,
                sku,
                LedgerDirection::Out,
                "6",
                "0",
                "out-1",
            ),
        )
        .await;
        assert_eq!(issued.cost_amount.raw(), 120_000);
        assert_eq!(issued.quantity_after.raw(), 140_000);

        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let reverse = entry(
            tenant,
            warehouse,
            sku,
            LedgerDirection::In,
            "6",
            "0",
            "reverse-out-1",
        );
        post_reversal_in_transaction(&mut tx, &reverse, issued.cost_amount)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE stock_cost_flows SET reversed=1,reversal_of=NULL \
             WHERE tenant_id=?1 AND direction='out' AND reversed=0",
        )
        .bind(tenant.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let after_reverse = post(
            &pool,
            &entry(
                tenant,
                warehouse,
                sku,
                LedgerDirection::Out,
                "10",
                "0",
                "out-2",
            ),
        )
        .await;
        // The first layer is whole again after the reverse, so the next issue
        // consumes ten units at its original cost rather than the residual four.
        assert_eq!(after_reverse.cost_amount.raw(), 200_000);
        assert_eq!(after_reverse.quantity_after.raw(), 100_000);
    }
}
