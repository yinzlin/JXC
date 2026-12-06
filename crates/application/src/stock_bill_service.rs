use std::sync::Arc;

use jxc_contracts::{
    CreateStockBillRequest, ExecuteStockBillRequest, StockBillDetailDto, StockBillDto,
};
use jxc_domain::*;

use crate::{
    ActorContext, AppError, DocumentNumberGenerator, ExecuteStockBill, ExecuteStockBillLine,
    StockBillRepository,
};

pub struct StockBillService {
    repository: Arc<dyn StockBillRepository>,
    warehouses: Arc<dyn WarehouseScopeRepository>,
    numbers: Arc<dyn DocumentNumberGenerator>,
}

impl StockBillService {
    pub fn new(
        repository: Arc<dyn StockBillRepository>,
        warehouses: Arc<dyn WarehouseScopeRepository>,
        numbers: Arc<dyn DocumentNumberGenerator>,
    ) -> Self {
        Self {
            repository,
            warehouses,
            numbers,
        }
    }

    fn require_bill_role(actor: &ActorContext, bill_type: StockBillType) -> Result<(), AppError> {
        let allowed = match bill_type {
            StockBillType::PurchaseIn => {
                actor.role.can_manage_inventory() || actor.role.can_manage_purchase()
            }
            StockBillType::SaleOut | StockBillType::ReturnIn => {
                actor.role.can_manage_inventory() || actor.role.can_manage_sales()
            }
            _ => actor.role.can_manage_inventory(),
        };
        if allowed {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    async fn require_warehouse_write(
        &self,
        actor: &ActorContext,
        warehouse_id: WarehouseId,
    ) -> Result<(), AppError> {
        let access = self
            .warehouses
            .effective_access(actor.tenant_id, actor.user_id, actor.role)
            .await?;
        if access
            .iter()
            .any(|item| item.warehouse_id == warehouse_id && item.can_write)
        {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    pub async fn create(
        &self,
        actor: ActorContext,
        request: CreateStockBillRequest,
        idempotency_key: &str,
    ) -> Result<StockBillDto, AppError> {
        let bill_type = StockBillType::parse(&request.bill_type)?;
        Self::require_bill_role(&actor, bill_type)?;
        if let Some(warehouse_id) = request.warehouse_id {
            self.require_warehouse_write(&actor, warehouse_id.into())
                .await?;
        }
        if bill_type == StockBillType::Transfer {
            let target = request
                .target_warehouse_id
                .ok_or_else(|| AppError::validation("调拨单缺少目标仓库"))?;
            self.require_warehouse_write(&actor, target.into()).await?;
        }
        if matches!(bill_type, StockBillType::Check) {
            let access = self
                .warehouses
                .effective_access(actor.tenant_id, actor.user_id, actor.role)
                .await?;
            let warehouse_id = request
                .warehouse_id
                .ok_or_else(|| AppError::validation("盘点单缺少仓库"))?;
            if !access
                .iter()
                .any(|item| item.warehouse_id == warehouse_id.into() && item.can_write)
            {
                return Err(AppError::Forbidden);
            }
        }
        let bill_id = StockBillId::new();
        let mut details = Vec::with_capacity(request.lines.len());
        for (index, line) in request.lines.iter().enumerate() {
            let quantity = line.quantity.parse::<Qty4>()?;
            let unit_price = line
                .unit_price
                .as_deref()
                .map(|value| value.parse::<Price6>())
                .transpose()?;
            let mut detail = if bill_type == StockBillType::Check {
                StockBillDetail::new_count_snapshot(
                    actor.tenant_id,
                    bill_id,
                    (index + 1) as i32,
                    line.sku_id.into(),
                    line.batch_no.clone(),
                )?
            } else {
                StockBillDetail::new(
                    actor.tenant_id,
                    bill_id,
                    (index + 1) as i32,
                    line.sku_id.into(),
                    line.batch_no.clone(),
                    quantity,
                    unit_price,
                )?
            };
            if bill_type == StockBillType::Damage {
                let direction = line
                    .direction
                    .as_deref()
                    .and_then(BillDirection::parse)
                    .filter(|direction| matches!(direction, BillDirection::In | BillDirection::Out))
                    .ok_or_else(|| {
                        AppError::validation("报损报溢明细必须指定 direction=in 或 out")
                    })?;
                detail.post_direction = Some(direction);
            }
            detail.source_detail_id = line.source_detail_id.map(|id| id.to_string());
            detail.remark = line.remark.clone();
            details.push(detail);
        }
        let bill_no = format!(
            "SB-{}-{}",
            bill_type.as_str(),
            self.numbers.next_purchase(actor.tenant_id)
        );
        let mut bill = StockBill::new(
            actor.tenant_id,
            bill_type,
            bill_no,
            request.warehouse_id.map(Into::into),
            request.target_warehouse_id.map(Into::into),
            details,
        )?;
        bill.partner_id = request.partner_id.map(Into::into);
        bill.source_bill_id = request.source_bill_id.map(Into::into);
        bill.source_doc_no = request.source_doc_no;
        bill.reason = request.reason;
        bill.responsible_employee_id = request.responsible_employee_id.map(Into::into);
        bill.remark = request.remark;
        if let Some(source_bill_id) = bill.source_bill_id {
            let source = self.load(actor.tenant_id, source_bill_id).await?;
            let expected_source = match bill_type {
                StockBillType::ReturnIn => StockBillType::SaleOut,
                StockBillType::ReturnOut => StockBillType::PurchaseIn,
                _ => {
                    return Err(AppError::validation("只有退货单允许在创建时指定来源单"));
                }
            };
            if source.bill_type != expected_source {
                return Err(AppError::validation("退货来源单类型不匹配"));
            }
        }
        let bill = self.repository.create(&bill, idempotency_key).await?;
        Ok(stock_bill_dto(&bill))
    }

    pub async fn submit(
        &self,
        actor: ActorContext,
        id: StockBillId,
        idempotency_key: &str,
    ) -> Result<StockBillDto, AppError> {
        self.transition(actor, id, StockBillStatus::Submitted, idempotency_key)
            .await
    }

    pub async fn approve(
        &self,
        actor: ActorContext,
        id: StockBillId,
        idempotency_key: &str,
    ) -> Result<StockBillDto, AppError> {
        self.transition(actor, id, StockBillStatus::Approved, idempotency_key)
            .await
    }

    pub async fn void(
        &self,
        actor: ActorContext,
        id: StockBillId,
        idempotency_key: &str,
    ) -> Result<StockBillDto, AppError> {
        self.transition(actor, id, StockBillStatus::Void, idempotency_key)
            .await
    }

    async fn transition(
        &self,
        actor: ActorContext,
        id: StockBillId,
        target: StockBillStatus,
        idempotency_key: &str,
    ) -> Result<StockBillDto, AppError> {
        let mut bill = self.load(actor.tenant_id, id).await?;
        Self::require_bill_role(&actor, bill.bill_type)?;
        if let Some(warehouse_id) = bill.warehouse_id {
            self.require_warehouse_write(&actor, warehouse_id).await?;
        }
        bill.transition(target)?;
        let bill = self.repository.save_status(&bill, idempotency_key).await?;
        Ok(stock_bill_dto(&bill))
    }

    pub async fn execute(
        &self,
        actor: ActorContext,
        id: StockBillId,
        request: ExecuteStockBillRequest,
        idempotency_key: &str,
    ) -> Result<StockBillDto, AppError> {
        let bill = self.load(actor.tenant_id, id).await?;
        Self::require_bill_role(&actor, bill.bill_type)?;
        let warehouse_id = bill
            .warehouse_id
            .ok_or_else(|| AppError::validation("单据缺少记账仓库"))?;
        self.require_warehouse_write(&actor, warehouse_id).await?;
        if bill.bill_type == StockBillType::Transfer {
            let target = bill
                .target_warehouse_id
                .ok_or_else(|| AppError::validation("调拨单缺少目标仓库"))?;
            self.require_warehouse_write(&actor, target).await?;
        }
        let command = ExecuteStockBill {
            bill_id: id,
            lines: request
                .lines
                .into_iter()
                .map(|line| {
                    Ok(ExecuteStockBillLine {
                        detail_id: line.detail_id.into(),
                        quantity: line.quantity.parse::<Qty4>()?,
                    })
                })
                .collect::<Result<Vec<_>, AppError>>()?,
            idempotency_key: idempotency_key.into(),
        };
        let bill = self.repository.execute(actor.tenant_id, command).await?;
        Ok(stock_bill_dto(&bill))
    }

    pub async fn get(
        &self,
        actor: ActorContext,
        id: StockBillId,
    ) -> Result<StockBillDto, AppError> {
        let bill = self.load(actor.tenant_id, id).await?;
        let access = self
            .warehouses
            .effective_access(actor.tenant_id, actor.user_id, actor.role)
            .await?;
        let readable = |warehouse_id| {
            access
                .iter()
                .any(|item| item.warehouse_id == warehouse_id && item.effective_read())
        };
        let source_allowed = bill.warehouse_id.is_none_or(readable);
        let target_allowed = bill.target_warehouse_id.is_none_or(readable);
        if !source_allowed || !target_allowed {
            return Err(AppError::Forbidden);
        }
        Ok(stock_bill_dto(&bill))
    }

    async fn load(&self, tenant_id: TenantId, id: StockBillId) -> Result<StockBill, AppError> {
        self.repository
            .find(tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("库存单据不存在")))
    }
}

pub fn stock_bill_dto(bill: &StockBill) -> StockBillDto {
    StockBillDto {
        id: bill.id.as_uuid(),
        bill_type: bill.bill_type.as_str().into(),
        bill_no: bill.bill_no.clone(),
        status: bill.status.as_str().into(),
        warehouse_id: bill.warehouse_id.map(|id| id.as_uuid()),
        target_warehouse_id: bill.target_warehouse_id.map(|id| id.as_uuid()),
        source_bill_id: bill.source_bill_id.map(|id| id.as_uuid()),
        reason: bill.reason.clone(),
        responsible_employee_id: bill.responsible_employee_id.map(|id| id.as_uuid()),
        version: bill.version,
        details: bill
            .details
            .iter()
            .map(|line| StockBillDetailDto {
                id: line.id.as_uuid(),
                line_no: line.line_no,
                sku_id: line.sku_id.as_uuid(),
                batch_no: line.batch_no.clone(),
                quantity: line.quantity.to_string(),
                executed_quantity: line.executed_quantity.to_string(),
                counted_quantity: line.counted_quantity.map(|value| value.to_string()),
                direction: line.post_direction.map(|value| value.as_str().into()),
                source_detail_id: line.source_detail_id.clone(),
                unit_price: line.unit_price.map(|value| value.to_string()),
                amount: line.amount.map(|value| value.to_string()),
                cost_price: line.cost_price.map(|value| value.to_string()),
                cost_amount: line.cost_amount.map(|value| value.to_string()),
            })
            .collect(),
    }
}
