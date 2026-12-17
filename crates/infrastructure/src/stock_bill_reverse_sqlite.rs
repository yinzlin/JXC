#![cfg(feature = "sqlite")]

use jxc_application::{AppError, LedgerDirection, LedgerEntry};
use jxc_domain::*;
use sqlx::SqliteConnection;

use crate::{
    error::InfraError,
    sqlite::support,
    stock_bill_sqlite::{closed_period_for_bill, load_details_tx, map_bill},
};

pub(crate) async fn reverse_execute(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
    actor_id: UserId,
    request_key: &str,
) -> Result<StockBill, AppError> {
    let reverse_key = format!("{bill_id}-reverse-{request_key}");
    let bill = load_bill(tx, tenant_id, bill_id).await?;
    let already: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_bill_executions \
         WHERE tenant_id=?1 AND bill_id=?2 AND reversal_key=?3",
    )
    .bind(tenant_id.to_string())
    .bind(bill_id.to_string())
    .bind(&reverse_key)
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if already > 0 {
        return load_bill(tx, tenant_id, bill_id).await;
    }
    if bill.legacy_order_id.is_some() {
        return Err(AppError::conflict(
            "旧采购/销售订单自动生成的单据不能直接反审核，请在原订单业务中冲销",
        ));
    }
    if !matches!(
        bill.status,
        StockBillStatus::Executing | StockBillStatus::Closed
    ) {
        return Err(AppError::conflict("只有执行中或已关闭的单据可以反审核"));
    }
    if let Some(period) = closed_period_for_bill(tx, tenant_id, bill_id).await? {
        return Err(AppError::conflict(format!(
            "会计期间 {period} 已结账，不能反审核，请先反结账"
        )));
    }

    let mut flows = load_flows(tx, tenant_id, bill_id).await?;
    let executed_details = executed_detail_ids(tx, tenant_id, bill_id).await?;
    if flows.is_empty() && executed_details.is_empty() {
        return Err(AppError::conflict("没有可反审核的执行记录"));
    }
    for flow in &flows {
        ensure_no_later_consumption(tx, tenant_id, bill_id, flow).await?;
    }

    // Resolve every original amount before the first posting. Historical rows
    // without a trustworthy cost link must fail closed instead of reversing 0.
    for flow in &mut flows {
        resolve_original_cost(tx, tenant_id, bill_id, flow).await?;
    }

    for flow in &flows {
        let reverse_direction = match flow.direction.as_str() {
            "in" => LedgerDirection::Out,
            "out" => LedgerDirection::In,
            "adjust" => LedgerDirection::Adjust,
            other => return Err(AppError::infrastructure(format!("未知流水方向 {other}"))),
        };
        let detail_id = flow
            .bill_detail_id
            .as_deref()
            .and_then(|id| uuid::Uuid::parse_str(id).ok())
            .map(StockBillDetailId::from_uuid)
            .ok_or_else(|| AppError::infrastructure("流水缺少有效明细关联"))?;
        let entry = LedgerEntry {
            tenant_id,
            warehouse_id: WarehouseId::from_uuid(
                uuid::Uuid::parse_str(&flow.warehouse_id)
                    .map_err(|_| AppError::infrastructure("无效 warehouse_id"))?,
            ),
            sku_id: SkuId::from_uuid(
                uuid::Uuid::parse_str(&flow.sku_id)
                    .map_err(|_| AppError::infrastructure("无效 sku_id"))?,
            ),
            batch_no: flow.batch_no.clone(),
            expire_date: None,
            direction: reverse_direction,
            movement_type: "reverse_original".into(),
            quantity: Qty4::from_raw(flow.qty),
            unit_cost: Price6::ZERO,
            cost_override: None,
            cost_layer_id: None,
            allow_negative_stock: true,
            expired_release: false,
            released_reserved_quantity: Qty4::ZERO,
            reference_type: "stock_bill_reverse".into(),
            reference_id: bill_id.to_string(),
            bill_id: Some(bill_id),
            bill_detail_id: Some(detail_id),
            source_line_key: format!("reverse:{}", flow.source_line_key),
            request_key: reverse_key.clone(),
            occurred_at: chrono::Utc::now(),
        };
        let result = crate::ledger_sqlite::post_reversal_in_transaction(
            &mut *tx,
            &entry,
            Money4::from_raw(flow.cost_amount.unwrap_or(0)),
        )
        .await?;
        let reverse_flow_id = result
            .stock_flow_id
            .ok_or_else(|| AppError::infrastructure("反向流水未返回 ID"))?;
        sqlx::query(
            "UPDATE stock_flows SET reversed=1,reversal_of=?1 WHERE id=?2 AND tenant_id=?3",
        )
        .bind(reverse_flow_id.to_string())
        .bind(&flow.id)
        .bind(tenant_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        // A FIFO issue writes one cost flow per consumed layer. Mark them all
        // reversed so every consumed layer is restored, not just the first.
        sqlx::query(
            "UPDATE stock_cost_flows SET reversed=1,reversal_of=?1 \
             WHERE tenant_id=?2 AND stock_flow_id=?3 AND reversed=0",
        )
        .bind(result.stock_cost_flow_id.map(|id| id.to_string()))
        .bind(tenant_id.to_string())
        .bind(&flow.id)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
    }

    restore_details(tx, tenant_id, &bill, &reverse_key, &executed_details).await?;

    let now = chrono::Utc::now();
    let updated = sqlx::query(
        "UPDATE stock_bills SET status='approved',version=version+1,updated_at=?3 \
         WHERE tenant_id=?1 AND id=?2 AND version=?4",
    )
    .bind(tenant_id.to_string())
    .bind(bill_id.to_string())
    .bind(support::timestamp(now))
    .bind(bill.version)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if updated.rows_affected() != 1 {
        return Err(AppError::conflict("单据已被其他操作修改，请重新加载"));
    }
    insert_audit(tx, tenant_id, actor_id, &bill, request_key).await?;
    load_bill(tx, tenant_id, bill_id).await
}

async fn insert_audit(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    actor_id: UserId,
    bill: &StockBill,
    request_key: &str,
) -> Result<(), AppError> {
    let detail = serde_json::json!({
        "bill_no": bill.bill_no,
        "bill_type": bill.bill_type.as_str(),
        "idempotency_key": request_key,
    });
    sqlx::query(
        "INSERT INTO audit_logs \
         (id,tenant_id,user_id,action,object_type,object_id,detail) \
         VALUES (?1,?2,?3,'stock_bill.reverse_execute','stock_bill',?4,?5)",
    )
    .bind(AuditLogId::new().to_string())
    .bind(tenant_id.to_string())
    .bind(actor_id.to_string())
    .bind(bill.id.to_string())
    .bind(serde_json::to_string(&detail).map_err(InfraError::message)?)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

async fn load_bill(
    tx: &mut SqliteConnection,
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

#[derive(sqlx::FromRow)]
struct ReverseFlow {
    id: String,
    direction: String,
    qty: i64,
    warehouse_id: String,
    sku_id: String,
    batch_no: String,
    source_line_key: String,
    bill_detail_id: Option<String>,
    cost_flow_id: Option<String>,
    cost_amount: Option<i64>,
    row_id: i64,
}

async fn load_flows(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
) -> Result<Vec<ReverseFlow>, AppError> {
    // Cost rows are resolved separately so a legacy schema or duplicate
    // historical matches cannot multiply the quantity flows being reversed.
    let flows = sqlx::query_as::<_, ReverseFlow>(
        "SELECT f.id,f.direction,f.qty,f.warehouse_id,f.sku_id,f.batch_no, \
                f.source_line_key,f.bill_detail_id, \
                NULL AS cost_flow_id,NULL AS cost_amount,f.rowid AS row_id \
         FROM stock_flows f \
         WHERE f.tenant_id=?1 AND f.bill_id=?2 AND f.reversed=0 \
           AND f.movement_type<>'reverse_original' \
         ORDER BY f.occurred_at DESC,f.rowid DESC",
    )
    .bind(tenant_id.to_string())
    .bind(bill_id.to_string())
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(flows)
}

async fn resolve_original_cost(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
    flow: &mut ReverseFlow,
) -> Result<(), AppError> {
    if flow.cost_amount.is_some() {
        return Ok(());
    }
    if let Some(cost_flow_id) = &flow.cost_flow_id {
        let amount = sqlx::query_scalar::<_, i64>(
            "SELECT amount FROM stock_cost_flows WHERE tenant_id=?1 AND id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(cost_flow_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?
        .ok_or_else(|| AppError::conflict("原成本流水不存在，拒绝按零成本反审核"))?;
        flow.cost_amount = Some(amount);
        return Ok(());
    }

    // One quantity flow may have several cost flows under FIFO; the reversal
    // must carry their combined amount and mark every one of them reversed.
    let direct: Option<i64> = sqlx::query_scalar(
        "SELECT SUM(amount) FROM stock_cost_flows \
         WHERE tenant_id=?1 AND stock_flow_id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(&flow.id)
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if let Some(amount) = direct {
        flow.cost_amount = Some(amount);
        return Ok(());
    }

    #[derive(sqlx::FromRow)]
    struct ExecCost {
        cost_flow_id: Option<String>,
        cost_amount: i64,
    }
    let executions = sqlx::query_as::<_, ExecCost>(
        "SELECT stock_cost_flow_id,cost_amount FROM stock_bill_executions \
         WHERE tenant_id=?1 AND stock_flow_id=?2 AND reversal_key IS NULL",
    )
    .bind(tenant_id.to_string())
    .bind(&flow.id)
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if executions.len() == 1 {
        let execution = &executions[0];
        if let Some(id) = &execution.cost_flow_id {
            let amount = sqlx::query_scalar::<_, i64>(
                "SELECT amount FROM stock_cost_flows WHERE tenant_id=?1 AND id=?2",
            )
            .bind(tenant_id.to_string())
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::conflict("执行行引用的原成本流水不存在"))?;
            flow.cost_flow_id = Some(id.clone());
            flow.cost_amount = Some(amount);
            return Ok(());
        }
        flow.cost_amount = Some(execution.cost_amount);
        return Ok(());
    }
    if executions.len() > 1 {
        return Err(AppError::conflict(format!(
            "流水 {} 对应多条执行记录，无法唯一确定原成本，拒绝反审核",
            flow.id
        )));
    }

    // 0045 only backfilled references on the main execution path. A single
    // same-detail/direction cost row is unambiguous; multiple partial
    // executions are not and must be repaired or reversed in reverse order.
    let detail_id = flow
        .bill_detail_id
        .as_deref()
        .ok_or_else(|| AppError::conflict("历史流水缺少明细关联，无法确定原成本"))?;
    let candidates: Vec<(String, i64)> = sqlx::query_as(
        "SELECT id,amount FROM stock_cost_flows \
         WHERE tenant_id=?1 AND bill_id=?2 AND bill_detail_id=?3 AND direction=?4",
    )
    .bind(tenant_id.to_string())
    .bind(bill_id.to_string())
    .bind(detail_id)
    .bind(&flow.direction)
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    match candidates.as_slice() {
        [(id, amount)] => {
            flow.cost_flow_id = Some(id.clone());
            flow.cost_amount = Some(*amount);
            Ok(())
        }
        [] => Err(AppError::conflict(format!(
            "流水 {} 缺少可核验的原成本金额，拒绝按零成本反审核",
            flow.id
        ))),
        _ => Err(AppError::conflict(format!(
            "流水 {} 匹配到多条历史成本流水，无法唯一确定原成本，拒绝反审核",
            flow.id
        ))),
    }
}

async fn executed_detail_ids(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
) -> Result<Vec<String>, AppError> {
    let ids = sqlx::query_scalar(
        "SELECT DISTINCT bill_detail_id FROM stock_bill_executions \
         WHERE tenant_id=?1 AND bill_id=?2 AND reversed=0 AND reversal_key IS NULL",
    )
    .bind(tenant_id.to_string())
    .bind(bill_id.to_string())
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(ids)
}

async fn ensure_no_later_consumption(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
    flow: &ReverseFlow,
) -> Result<(), AppError> {
    let later: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_flows later \
         WHERE later.tenant_id=?1 AND later.warehouse_id=?2 AND later.sku_id=?3 \
           AND later.batch_no=?4 AND later.reversed=0 \
           AND later.movement_type<>'reverse_original' \
           AND later.bill_id IS NOT ?6 \
           AND later.rowid>?5 \
           AND (later.direction='out' OR later.direction='adjust')",
    )
    .bind(tenant_id.to_string())
    .bind(&flow.warehouse_id)
    .bind(&flow.sku_id)
    .bind(&flow.batch_no)
    .bind(flow.row_id)
    .bind(bill_id.to_string())
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if later > 0 {
        return Err(AppError::conflict(format!(
            "流水 {} 之后存在后续库存消耗或成本调整，请先反审核后续单据",
            flow.id
        )));
    }
    Ok(())
}

async fn restore_details(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    bill: &StockBill,
    reverse_key: &str,
    detail_ids: &[String],
) -> Result<(), AppError> {
    for line in &bill.details {
        let detail_id = line.id.to_string();
        if !detail_ids.contains(&detail_id) {
            continue;
        }
        // Details accumulate input quantities once at execution/shipment;
        // receive/shortage rows only settle in-transit stock. Zero-difference
        // count lines and cost-adjust lines have zero quantity flows but still
        // own an execution row and must be restorable.
        let executed: Option<i64> = sqlx::query_scalar(
            "SELECT SUM(qty) FROM stock_bill_executions \
             WHERE tenant_id=?1 AND bill_detail_id=?2 AND reversed=0 \
               AND reversal_key IS NULL AND stage NOT IN ('receive','shortage')",
        )
        .bind(tenant_id.to_string())
        .bind(&detail_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if bill.bill_type != StockBillType::Check && bill.bill_type != StockBillType::CostAdjust {
            let restore = Qty4::from_raw(executed.unwrap_or(0));
            let remaining = line
                .executed_quantity
                .checked_sub(restore)
                .map_err(AppError::from)?;
            if remaining.raw() != 0 {
                return Err(AppError::conflict(format!(
                    "明细 {} 的执行数量与流水不一致，拒绝自动反审核",
                    line.line_no
                )));
            }
        }
        sqlx::query(
            "UPDATE stock_bill_details SET executed_qty=0,cost_price=NULL,cost_amount=NULL, \
               counted_qty=CASE WHEN ?3='check' THEN NULL ELSE counted_qty END \
             WHERE tenant_id=?1 AND id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(&detail_id)
        .bind(bill.bill_type.as_str())
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
    }

    sqlx::query(
        "UPDATE stock_bill_executions SET reversed=1 \
         WHERE tenant_id=?1 AND bill_id=?2 AND reversed=0",
    )
    .bind(tenant_id.to_string())
    .bind(bill.id.to_string())
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    for detail_id in detail_ids {
        sqlx::query(
            "INSERT INTO stock_bill_executions \
             (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount, \
              idempotency_key,executed_at,stage,reversed,reversal_key) \
             VALUES (?1,?2,?3,?4,'adjust',0,0,?5,?6,'reverse',1,?5)",
        )
        .bind(StockFlowId::new().to_string())
        .bind(tenant_id.to_string())
        .bind(bill.id.to_string())
        .bind(detail_id)
        .bind(reverse_key)
        .bind(support::timestamp(chrono::Utc::now()))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
    }
    Ok(())
}
