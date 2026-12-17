#![cfg(feature = "postgres")]

use jxc_application::{AppError, LedgerDirection, LedgerEntry};
use jxc_domain::*;
use sqlx::{FromRow, PgConnection};

use crate::{
    error::InfraError,
    stock_bill_pg::{closed_period_for_bill, load_details, map_bill},
};

pub(crate) async fn reverse_execute(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
    actor_id: UserId,
    request_key: &str,
) -> Result<StockBill, AppError> {
    let reverse_key = format!("{bill_id}-reverse-{request_key}");
    let bill = load_bill(tx, tenant_id, bill_id).await?;
    let already: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_bill_executions \
         WHERE tenant_id=$1 AND bill_id=$2 AND reversal_key=$3",
    )
    .bind(tenant_id.as_uuid())
    .bind(bill_id.as_uuid())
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

    // Lock the stocks before any read of flows or executed rows. On READ
    // COMMITTED every statement inside the locked window will observe a
    // post-commit snapshot of any concurrent reversal, so we cannot end up
    // with stale in-memory flows after the lock is granted.
    lock_flow_stocks_pre_flows(tx, tenant_id, &bill).await?;

    let mut flows = load_flows(tx, tenant_id, bill_id).await?;
    let executed_details = executed_detail_ids(tx, tenant_id, bill_id).await?;
    if flows.is_empty() && executed_details.is_empty() {
        return Err(AppError::conflict("没有可反审核的执行记录"));
    }
    for flow in &flows {
        ensure_no_later_consumption(tx, tenant_id, bill_id, flow).await?;
    }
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
            .map(StockBillDetailId::from_uuid)
            .ok_or_else(|| AppError::infrastructure("流水缺少有效明细关联"))?;
        let entry = LedgerEntry {
            tenant_id,
            warehouse_id: WarehouseId::from_uuid(flow.warehouse_id),
            sku_id: SkuId::from_uuid(flow.sku_id),
            batch_no: flow.batch_no.clone(),
            expire_date: None,
            direction: reverse_direction,
            movement_type: "reverse_original".into(),
            quantity: Qty4::from_decimal(flow.qty)?,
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
        let result = crate::ledger_pg::post_reversal_in_transaction(
            &mut *tx,
            &entry,
            Money4::from_decimal(flow.cost_amount.unwrap_or(rust_decimal::Decimal::ZERO))?,
        )
        .await?;
        let reverse_flow_id = result
            .stock_flow_id
            .ok_or_else(|| AppError::infrastructure("反向流水未返回 ID"))?;
        sqlx::query(
            "UPDATE stock_flows SET reversed=TRUE,reversal_of=$1 WHERE id=$2 AND tenant_id=$3",
        )
        .bind(reverse_flow_id.as_uuid())
        .bind(flow.id)
        .bind(tenant_id.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        // A FIFO issue writes one cost flow per consumed layer. Mark them all
        // reversed so every consumed layer is restored, not just the first.
        sqlx::query(
            "UPDATE stock_cost_flows SET reversed=TRUE,reversal_of=$1 \
             WHERE tenant_id=$2 AND stock_flow_id=$3 AND reversed=FALSE",
        )
        .bind(result.stock_cost_flow_id.map(|id| id.as_uuid()))
        .bind(tenant_id.as_uuid())
        .bind(flow.id)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
    }

    restore_details(tx, tenant_id, &bill, &reverse_key, &executed_details).await?;

    let updated = sqlx::query(
        "UPDATE stock_bills SET status='approved',version=version+1,updated_at=NOW() \
         WHERE tenant_id=$1 AND id=$2 AND version=$3",
    )
    .bind(tenant_id.as_uuid())
    .bind(bill_id.as_uuid())
    .bind(i32::try_from(bill.version).unwrap_or(i32::MAX))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if updated.rows_affected() != 1 {
        return Err(AppError::conflict("单据已被其他操作修改，请重新加载"));
    }
    let detail = serde_json::json!({
        "bill_no": bill.bill_no,
        "bill_type": bill.bill_type.as_str(),
        "idempotency_key": request_key,
    });
    sqlx::query(
        "INSERT INTO audit_logs \
         (id,tenant_id,user_id,action,object_type,object_id,detail) \
         VALUES ($1,$2,$3,'stock_bill.reverse_execute','stock_bill',$4,$5)",
    )
    .bind(AuditLogId::new().as_uuid())
    .bind(tenant_id.as_uuid())
    .bind(actor_id.as_uuid())
    .bind(bill.id.to_string())
    .bind(detail)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    load_bill(tx, tenant_id, bill_id).await
}

async fn load_bill(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
) -> Result<StockBill, AppError> {
    let row = sqlx::query_as::<_, crate::stock_bill_pg::BillRow>(
        "SELECT * FROM stock_bills WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
    )
    .bind(tenant_id.as_uuid())
    .bind(bill_id.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?
    .ok_or_else(|| AppError::not_found("库存单据不存在"))?;
    let details = load_details(tx, tenant_id, bill_id, true).await?;
    map_bill(row, details)
}

#[derive(FromRow)]
struct ReverseFlow {
    id: uuid::Uuid,
    direction: String,
    qty: rust_decimal::Decimal,
    warehouse_id: uuid::Uuid,
    sku_id: uuid::Uuid,
    batch_no: String,
    source_line_key: String,
    bill_detail_id: Option<uuid::Uuid>,
    cost_flow_id: Option<uuid::Uuid>,
    cost_amount: Option<rust_decimal::Decimal>,
    posting_seq: i64,
}

async fn load_flows(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
) -> Result<Vec<ReverseFlow>, AppError> {
    let flows = sqlx::query_as::<_, ReverseFlow>(
        "SELECT f.id,f.direction,f.qty,f.warehouse_id,f.sku_id,f.batch_no, \
                f.source_line_key,f.bill_detail_id, \
                NULL::uuid AS cost_flow_id,NULL::numeric AS cost_amount,f.posting_seq \
         FROM stock_flows f \
         WHERE f.tenant_id=$1 AND f.bill_id=$2 AND f.reversed=FALSE \
           AND f.movement_type<>'reverse_original' \
         ORDER BY f.posting_seq DESC",
    )
    .bind(tenant_id.as_uuid())
    .bind(bill_id.as_uuid())
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(flows)
}

async fn resolve_original_cost(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
    flow: &mut ReverseFlow,
) -> Result<(), AppError> {
    if flow.cost_amount.is_some() {
        return Ok(());
    }
    // One quantity flow may have several cost flows under FIFO; the reversal
    // must carry their combined amount and mark every one of them reversed.
    let direct: Option<rust_decimal::Decimal> = sqlx::query_scalar(
        "SELECT SUM(amount) FROM stock_cost_flows \
         WHERE tenant_id=$1 AND stock_flow_id=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(flow.id)
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if let Some(amount) = direct {
        flow.cost_amount = Some(amount);
        return Ok(());
    }

    #[derive(FromRow)]
    struct ExecCost {
        cost_flow_id: Option<uuid::Uuid>,
        cost_amount: rust_decimal::Decimal,
    }
    let executions = sqlx::query_as::<_, ExecCost>(
        "SELECT stock_cost_flow_id,cost_amount FROM stock_bill_executions \
         WHERE tenant_id=$1 AND stock_flow_id=$2 AND reversal_key IS NULL",
    )
    .bind(tenant_id.as_uuid())
    .bind(flow.id)
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if executions.len() == 1 {
        let execution = &executions[0];
        if let Some(id) = execution.cost_flow_id {
            let amount = sqlx::query_scalar::<_, rust_decimal::Decimal>(
                "SELECT amount FROM stock_cost_flows WHERE tenant_id=$1 AND id=$2",
            )
            .bind(tenant_id.as_uuid())
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::conflict("执行行引用的原成本流水不存在"))?;
            flow.cost_flow_id = Some(id);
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

    let detail_id = flow
        .bill_detail_id
        .ok_or_else(|| AppError::conflict("历史流水缺少明细关联，无法确定原成本"))?;
    let candidates: Vec<(uuid::Uuid, rust_decimal::Decimal)> = sqlx::query_as(
        "SELECT id,amount FROM stock_cost_flows \
         WHERE tenant_id=$1 AND bill_id=$2 AND bill_detail_id=$3 AND direction=$4",
    )
    .bind(tenant_id.as_uuid())
    .bind(bill_id.as_uuid())
    .bind(detail_id)
    .bind(&flow.direction)
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    match candidates.as_slice() {
        [(id, amount)] => {
            flow.cost_flow_id = Some(*id);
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
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
) -> Result<Vec<uuid::Uuid>, AppError> {
    let ids = sqlx::query_scalar(
        "SELECT DISTINCT bill_detail_id FROM stock_bill_executions \
         WHERE tenant_id=$1 AND bill_id=$2 AND reversed=FALSE AND reversal_key IS NULL",
    )
    .bind(tenant_id.as_uuid())
    .bind(bill_id.as_uuid())
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(ids)
}

async fn ensure_no_later_consumption(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill_id: StockBillId,
    flow: &ReverseFlow,
) -> Result<(), AppError> {
    let later: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_flows later \
         WHERE later.tenant_id=$1 AND later.warehouse_id=$2 AND later.sku_id=$3 \
           AND later.batch_no=$4 AND later.reversed=FALSE \
           AND later.movement_type<>'reverse_original' \
           AND later.bill_id IS DISTINCT FROM $6 \
           AND later.posting_seq>$5 \
           AND (later.direction='out' OR later.direction='adjust')",
    )
    .bind(tenant_id.as_uuid())
    .bind(flow.warehouse_id)
    .bind(flow.sku_id)
    .bind(&flow.batch_no)
    .bind(flow.posting_seq)
    .bind(bill_id.as_uuid())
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

async fn lock_flow_stocks_pre_flows(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill: &StockBill,
) -> Result<(), AppError> {
    // Every detail on the bill is a candidate lock key even when it has no
    // quantity flow (zero-difference count, partial execution). If another
    // reversal is still running we wait here and re-read flows afterwards.
    let mut keys = std::collections::BTreeSet::new();
    if let Some(warehouse_id) = bill.warehouse_id {
        for line in &bill.details {
            keys.insert((
                warehouse_id.as_uuid(),
                line.sku_id.as_uuid(),
                line.batch_no.clone(),
            ));
        }
    }
    for (warehouse_id, sku_id, batch_no) in keys {
        sqlx::query(
            "SELECT id FROM stocks WHERE tenant_id=$1 \
               AND warehouse_id=$2 AND sku_id=$3 AND batch_no=$4 FOR UPDATE",
        )
        .bind(tenant_id.as_uuid())
        .bind(warehouse_id)
        .bind(sku_id)
        .bind(batch_no)
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)?;
    }
    Ok(())
}

async fn restore_details(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    bill: &StockBill,
    reverse_key: &str,
    detail_ids: &[uuid::Uuid],
) -> Result<(), AppError> {
    for line in &bill.details {
        if !detail_ids.contains(&line.id.as_uuid()) {
            continue;
        }
        let executed: Option<rust_decimal::Decimal> = sqlx::query_scalar(
            "SELECT SUM(qty) FROM stock_bill_executions \
             WHERE tenant_id=$1 AND bill_detail_id=$2 AND reversed=FALSE \
               AND reversal_key IS NULL AND stage NOT IN ('receive','shortage')",
        )
        .bind(tenant_id.as_uuid())
        .bind(line.id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if bill.bill_type != StockBillType::Check && bill.bill_type != StockBillType::CostAdjust {
            let restore = Qty4::from_decimal(executed.unwrap_or(rust_decimal::Decimal::ZERO))?;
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
               counted_qty=CASE WHEN $3='check' THEN NULL ELSE counted_qty END \
             WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(line.id.as_uuid())
        .bind(bill.bill_type.as_str())
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
    }

    sqlx::query(
        "UPDATE stock_bill_executions SET reversed=TRUE \
         WHERE tenant_id=$1 AND bill_id=$2 AND reversed=FALSE",
    )
    .bind(tenant_id.as_uuid())
    .bind(bill.id.as_uuid())
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    for detail_id in detail_ids {
        sqlx::query(
            "INSERT INTO stock_bill_executions \
             (id,tenant_id,bill_id,bill_detail_id,direction,qty,cost_amount, \
              idempotency_key,executed_at,stage,reversed,reversal_key) \
             VALUES ($1,$2,$3,$4,'adjust',0,0,$5,NOW(),'reverse',TRUE,$5)",
        )
        .bind(StockFlowId::new().as_uuid())
        .bind(tenant_id.as_uuid())
        .bind(bill.id.as_uuid())
        .bind(detail_id)
        .bind(reverse_key)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
    }
    Ok(())
}
