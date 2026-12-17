use std::sync::Arc;

use chrono::Utc;
use jxc_contracts::{
    ChangeMonthEndClosingRequest, CreateMonthEndClosingRequest, MonthEndAdjustmentDto,
    MonthEndClosingDto,
};
use jxc_domain::{
    AuditLogId, AuditLogRepository, GoodsRepository, MONTH_END_REFERENCE_TYPE, MonthEndClosing,
    MonthEndClosingId, MonthEndClosingRepository, MonthEndClosingStatus, Page, Qty4, SkuId,
    TenantId, UserId, WarehouseRepository, period_date_bounds, validate_period,
};

use crate::{
    AccountingPeriodRepository, AccountingPeriodStatus, ActorContext, AppError, LedgerDirection,
    LedgerEntry, StockLedger, require_admin,
};

/// 全月一次加权平均的月结流程。计算只读流水并生成报告；复核与锁定由管理员
/// 分两步完成，锁定才按批次生成零数量成本调整流水，因此重复计算不重复调整。
pub struct MonthEndClosingService {
    closings: Arc<dyn MonthEndClosingRepository>,
    ledger: Arc<dyn StockLedger>,
    periods: Arc<dyn AccountingPeriodRepository>,
    audit_logs: Arc<dyn AuditLogRepository>,
    skus: Arc<dyn GoodsRepository>,
    warehouses: Arc<dyn WarehouseRepository>,
}

impl MonthEndClosingService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        closings: Arc<dyn MonthEndClosingRepository>,
        ledger: Arc<dyn StockLedger>,
        periods: Arc<dyn AccountingPeriodRepository>,
        audit_logs: Arc<dyn AuditLogRepository>,
        skus: Arc<dyn GoodsRepository>,
        warehouses: Arc<dyn WarehouseRepository>,
    ) -> Self {
        Self {
            closings,
            ledger,
            periods,
            audit_logs,
            skus,
            warehouses,
        }
    }

    pub async fn calculate(
        &self,
        actor: ActorContext,
        request: CreateMonthEndClosingRequest,
    ) -> Result<MonthEndClosingDto, AppError> {
        require_admin(actor.role)?;
        let period = validate_period(&request.period)?.to_string();
        let warehouse_id = request
            .warehouse_id
            .trim()
            .parse()
            .map_err(|_| AppError::validation("仓库 ID 无效"))?;
        let sku_id = request
            .sku_id
            .trim()
            .parse::<SkuId>()
            .map_err(|_| AppError::validation("SKU ID 无效"))?;
        self.warehouses
            .find(actor.tenant_id, warehouse_id)
            .await?
            .ok_or_else(|| AppError::not_found("仓库不存在"))?;
        self.skus
            .find_sku(actor.tenant_id, sku_id)
            .await?
            .ok_or_else(|| AppError::not_found("SKU 不存在"))?;
        self.reject_if_closed(actor.tenant_id, &period).await?;

        if self
            .closings
            .active(actor.tenant_id, &period, warehouse_id, sku_id)
            .await?
            .is_some()
        {
            return Err(AppError::conflict(
                "该期间/仓库/SKU 已有月结单，请先完成或反结账",
            ));
        }

        let input = self
            .closings
            .load_calculation_input(actor.tenant_id, &period, warehouse_id, sku_id)
            .await?;
        let result = jxc_domain::MonthlyAverageCosting::close(input.clone())?;
        let now = Utc::now();
        let closing = MonthEndClosing::new(
            actor.tenant_id,
            period,
            warehouse_id,
            sku_id,
            &input,
            result,
            actor.user_id,
            now,
        )?;
        self.closings.create(&closing).await?;
        self.append_audit(actor.tenant_id, actor.user_id, &closing, "calculate", None)
            .await?;
        Ok(to_dto(&closing))
    }

    pub async fn get(
        &self,
        actor: ActorContext,
        id: MonthEndClosingId,
    ) -> Result<MonthEndClosingDto, AppError> {
        self.closings
            .get(actor.tenant_id, id)
            .await?
            .map(|closing| to_dto(&closing))
            .ok_or_else(|| AppError::not_found("月结单不存在"))
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        period: Option<&str>,
        warehouse_id: Option<jxc_domain::WarehouseId>,
        sku_id: Option<SkuId>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<MonthEndClosingDto>, AppError> {
        if let Some(raw) = period {
            validate_period(raw)?;
        }
        let page = self
            .closings
            .list(
                actor.tenant_id,
                period,
                warehouse_id,
                sku_id,
                limit.clamp(1, 200),
                offset.max(0),
            )
            .await?;
        Ok(Page {
            items: page.items.iter().map(to_dto).collect(),
            total: page.total,
        })
    }

    pub async fn review(
        &self,
        actor: ActorContext,
        id: MonthEndClosingId,
        _request: ChangeMonthEndClosingRequest,
    ) -> Result<MonthEndClosingDto, AppError> {
        require_admin(actor.role)?;
        let existing = self.load(actor.tenant_id, id).await?;
        let reviewed = existing.review(actor.user_id, Utc::now())?;
        self.transition(&existing, &reviewed, None, "review", actor.user_id)
            .await?;
        Ok(to_dto(&reviewed))
    }

    pub async fn lock(
        &self,
        actor: ActorContext,
        id: MonthEndClosingId,
        _request: ChangeMonthEndClosingRequest,
    ) -> Result<MonthEndClosingDto, AppError> {
        require_admin(actor.role)?;
        let existing = self.load(actor.tenant_id, id).await?;
        if existing.status == MonthEndClosingStatus::Locked {
            return Ok(to_dto(&existing));
        }
        self.reject_if_closed(actor.tenant_id, &existing.period)
            .await?;
        let locked = existing.lock(actor.user_id, Utc::now())?;
        let batches = self
            .closings
            .load_batch_balances(actor.tenant_id, existing.warehouse_id, existing.sku_id)
            .await?;
        let end = period_date_bounds(&existing.period)?.1;
        // Post at the next period boundary so the adjustment never re-enters
        // the calculation input of the period being closed.
        let occurred_at = end.and_hms_opt(0, 0, 0).unwrap().and_utc();

        for batch in batches {
            let entry = LedgerEntry {
                tenant_id: actor.tenant_id,
                warehouse_id: existing.warehouse_id,
                sku_id: existing.sku_id,
                batch_no: batch.batch_no.clone(),
                expire_date: None,
                direction: LedgerDirection::Adjust,
                movement_type: "month_end_adjust".into(),
                quantity: Qty4::ZERO,
                unit_cost: locked.final_average_cost,
                cost_override: None,
                cost_layer_id: None,
                allow_negative_stock: false,
                expired_release: false,
                released_reserved_quantity: Qty4::ZERO,
                reference_type: MONTH_END_REFERENCE_TYPE.into(),
                reference_id: existing.id.to_string(),
                bill_id: None,
                bill_detail_id: None,
                source_line_key: format!("adjust:{}", batch.batch_no),
                request_key: format!("month-end-adjust:{}:{}", existing.id, batch.batch_no),
                occurred_at,
            };
            self.ledger.post_month_end_adjustment(&entry).await?;
        }

        self.transition(&existing, &locked, None, "lock", actor.user_id)
            .await?;
        Ok(to_dto(&locked))
    }

    pub async fn reopen(
        &self,
        actor: ActorContext,
        id: MonthEndClosingId,
        request: ChangeMonthEndClosingRequest,
    ) -> Result<MonthEndClosingDto, AppError> {
        require_admin(actor.role)?;
        let existing = self.load(actor.tenant_id, id).await?;
        self.reject_if_closed(actor.tenant_id, &existing.period)
            .await?;
        let reason = request
            .reason
            .ok_or_else(|| AppError::validation("月结反结账必须填写原因"))?;
        let now = Utc::now();
        let reopened = existing.reopen(actor.user_id, reason.clone(), now)?;
        let changed = self
            .closings
            .reopen(actor.tenant_id, id, actor.user_id, &reason, now)
            .await?;
        if changed == 0 {
            return Err(AppError::conflict(
                "月结单状态已被其他操作修改，请刷新后重试",
            ));
        }
        self.append_audit(
            actor.tenant_id,
            actor.user_id,
            &reopened,
            "reopen",
            Some(&reason),
        )
        .await?;
        Ok(to_dto(&reopened))
    }

    async fn load(
        &self,
        tenant_id: TenantId,
        id: MonthEndClosingId,
    ) -> Result<MonthEndClosing, AppError> {
        self.closings
            .get(tenant_id, id)
            .await?
            .ok_or_else(|| AppError::not_found("月结单不存在"))
    }

    async fn transition(
        &self,
        from: &MonthEndClosing,
        to: &MonthEndClosing,
        reason: Option<&str>,
        action: &str,
        actor_id: UserId,
    ) -> Result<(), AppError> {
        let changed = self
            .closings
            .transition(
                to.tenant_id,
                to.id,
                from.status,
                to.status,
                actor_id,
                reason,
                to.updated_at,
            )
            .await?;
        if changed == 0 {
            return Err(AppError::conflict(
                "月结单状态已被其他操作修改，请刷新后重试",
            ));
        }
        self.append_audit(to.tenant_id, actor_id, to, action, reason)
            .await
    }

    async fn reject_if_closed(&self, tenant_id: TenantId, period: &str) -> Result<(), AppError> {
        let rows = self
            .periods
            .list(tenant_id, Some(period), Some(period))
            .await?;
        if rows
            .iter()
            .any(|row| row.status == AccountingPeriodStatus::Closed)
        {
            return Err(AppError::conflict(format!(
                "会计期间 {period} 已结账，请先反结账后再处理月结"
            )));
        }
        Ok(())
    }

    async fn append_audit(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        closing: &MonthEndClosing,
        action: &str,
        reason: Option<&str>,
    ) -> Result<(), AppError> {
        let detail = serde_json::json!({
            "closing_id": closing.id.to_string(),
            "period": closing.period,
            "warehouse_id": closing.warehouse_id.to_string(),
            "sku_id": closing.sku_id.to_string(),
            "status": closing.status.as_str(),
            "final_average_cost": closing.final_average_cost.to_string(),
            "adjustment_amount": closing.inventory_adjustment_amount.to_string(),
            "reason": reason,
        });
        let action = format!("month_end_closing.{action}");
        self.audit_logs
            .append(
                AuditLogId::new(),
                Some(tenant_id),
                Some(user_id),
                &action,
                "month_end_closing",
                Some(&closing.id.to_string()),
                detail,
            )
            .await?;
        Ok(())
    }
}

fn to_dto(closing: &MonthEndClosing) -> MonthEndClosingDto {
    MonthEndClosingDto {
        id: closing.id.to_string(),
        period: closing.period.clone(),
        warehouse_id: closing.warehouse_id.to_string(),
        sku_id: closing.sku_id.to_string(),
        status: closing.status.as_str().to_string(),
        opening_quantity: closing.opening_quantity.to_string(),
        opening_amount: closing.opening_amount.to_string(),
        receipt_quantity: closing.receipt_quantity.to_string(),
        receipt_amount: closing.receipt_amount.to_string(),
        available_quantity: closing.available_quantity.to_string(),
        available_amount: closing.available_amount.to_string(),
        final_average_cost: closing.final_average_cost.to_string(),
        issue_quantity: closing.issue_quantity.to_string(),
        provisional_issue_amount: closing.provisional_issue_amount.to_string(),
        final_issue_amount: closing.final_issue_amount.to_string(),
        ending_quantity: closing.ending_quantity.to_string(),
        ending_amount_before: closing.ending_amount_before.to_string(),
        ending_amount_after: closing.ending_amount_after.to_string(),
        inventory_adjustment_amount: closing.inventory_adjustment_amount.to_string(),
        lines: closing
            .lines
            .iter()
            .map(|line| MonthEndAdjustmentDto {
                cost_flow_id: line.cost_flow_id.to_string(),
                quantity: line.quantity.to_string(),
                provisional_unit_cost: line.provisional_unit_cost.to_string(),
                provisional_amount: line.provisional_amount.to_string(),
                final_unit_cost: line.final_unit_cost.to_string(),
                final_amount: line.final_amount.to_string(),
                adjustment_amount: line.adjustment_amount.to_string(),
            })
            .collect(),
        calculated_by: closing.calculated_by.to_string(),
        calculated_at: closing.calculated_at.to_rfc3339(),
        reviewed_by: closing.reviewed_by.map(|id| id.to_string()),
        reviewed_at: closing.reviewed_at.map(|at| at.to_rfc3339()),
        locked_by: closing.locked_by.map(|id| id.to_string()),
        locked_at: closing.locked_at.map(|at| at.to_rfc3339()),
        reopened_by: closing.reopened_by.map(|id| id.to_string()),
        reopened_at: closing.reopened_at.map(|at| at.to_rfc3339()),
        reason: closing.reason.clone(),
        created_at: closing.created_at.to_rfc3339(),
        updated_at: closing.updated_at.to_rfc3339(),
    }
}
