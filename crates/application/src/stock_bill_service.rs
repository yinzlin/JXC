use std::{collections::BTreeSet, sync::Arc};

use chrono::{NaiveDate, TimeZone, Utc};
use jxc_contracts::{
    CountPolicyDto, CreateStockBillRequest, ExecuteStockBillRequest, Page, ReceiveTransitRequest,
    RecountLineDto, RecountStockBillResponse, StockBillDetailDto, StockBillDto,
    StockBillListItemDto, StockBillListQuery,
};
use jxc_domain::*;

use crate::{
    ActorContext, AppError, DocumentNumberGenerator, ExecuteStockBill, ExecuteStockBillLine,
    ReceiveTransitBill, StockBillFilter, StockBillRepository, pagination,
};

pub struct StockBillService {
    repository: Arc<dyn StockBillRepository>,
    warehouses: Arc<dyn WarehouseScopeRepository>,
    numbers: Arc<dyn DocumentNumberGenerator>,
    audit: Arc<dyn AuditLogRepository>,
}

impl StockBillService {
    pub fn new(
        repository: Arc<dyn StockBillRepository>,
        warehouses: Arc<dyn WarehouseScopeRepository>,
        numbers: Arc<dyn DocumentNumberGenerator>,
        audit: Arc<dyn AuditLogRepository>,
    ) -> Self {
        Self {
            repository,
            warehouses,
            numbers,
            audit,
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
        // In-transit transfers separate shipping from receipt: target write
        // permission is required only for immediate transfers at creation /
        // shipping, and always at arrival confirmation. Resolve the tenant
        // default before deciding whether the target grant is needed.
        let transit_warehouse_id = if bill_type == StockBillType::Transfer {
            match request.transit_warehouse_id {
                Some(transit) => Some(WarehouseId::from(transit)),
                None => {
                    self.repository
                        .default_transit_warehouse(actor.tenant_id)
                        .await?
                }
            }
        } else {
            None
        };
        if bill_type == StockBillType::Transfer && transit_warehouse_id.is_none() {
            let target = request
                .target_warehouse_id
                .map(WarehouseId::from)
                .ok_or_else(|| AppError::validation("调拨单缺少目标仓库"))?;
            self.require_warehouse_write(&actor, target).await?;
        }
        if let Some(transit) = transit_warehouse_id {
            self.require_warehouse_write(&actor, transit).await?;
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
            if bill_type == StockBillType::Check {
                // Count snapshots use qty=0 initially, but an explicit unit
                // price may be required by the specified gain-cost policy.
                detail.unit_price = unit_price;
            }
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
            detail.expire_date = line.expire_date;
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
        if let Some(bill_date) = request.bill_date {
            bill.bill_date = bill_date;
        }
        bill.transit_warehouse_id = transit_warehouse_id;
        bill.source_bill_id = request.source_bill_id.map(Into::into);
        bill.source_doc_no = request.source_doc_no;
        bill.reason = request.reason;
        bill.responsible_employee_id = request.responsible_employee_id.map(Into::into);
        bill.remark = request.remark;
        bill.validate_transit()?;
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
            // Shipping only consumes the source warehouse and, for in-transit
            // bills, credits the transit warehouse. Target write permission is
            // enforced at receipt time, so source keepers can ship independently.
            if bill.transit_warehouse_id.is_none() {
                let target = bill
                    .target_warehouse_id
                    .ok_or_else(|| AppError::validation("调拨单缺少目标仓库"))?;
                self.require_warehouse_write(&actor, target).await?;
            }
            if let Some(transit) = bill.transit_warehouse_id {
                self.require_warehouse_write(&actor, transit).await?;
            }
        }
        let expected_version = bill.version;
        let release_reason = if request.release_expired {
            if !actor.role.can_manage_inventory() {
                return Err(AppError::Forbidden);
            }
            Some(
                request
                    .release_reason
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| AppError::validation("过期批次放行必须填写原因"))?
                    .to_string(),
            )
        } else {
            None
        };
        let command = ExecuteStockBill {
            bill_id: id,
            lines: request
                .lines
                .into_iter()
                .map(|line| {
                    Ok(ExecuteStockBillLine {
                        detail_id: line.detail_id.into(),
                        quantity: line.quantity.parse::<Qty4>()?,
                        cost_layer_id: line.cost_layer_id.map(CostLayerId::from),
                    })
                })
                .collect::<Result<Vec<_>, AppError>>()?,
            idempotency_key: idempotency_key.into(),
            release_expired: request.release_expired,
        };
        let bill = self.repository.execute(actor.tenant_id, command).await?;
        if let Some(reason) = release_reason.filter(|_| bill.version > expected_version) {
            // Audit only a successful posting; failed executions roll back
            // and must not claim that an expired batch was released.
            self.audit
                .append(
                    AuditLogId::new(),
                    Some(actor.tenant_id),
                    Some(actor.user_id),
                    "stock.expired_release",
                    "stock_bill",
                    Some(&id.to_string()),
                    serde_json::json!({
                        "bill_no": bill.bill_no,
                        "bill_type": bill.bill_type.as_str(),
                        "reason": reason,
                    }),
                )
                .await
                .map_err(AppError::from)?;
        }
        Ok(stock_bill_dto(&bill))
    }

    pub async fn reverse_execute(
        &self,
        actor: ActorContext,
        id: StockBillId,
        idempotency_key: &str,
    ) -> Result<StockBillDto, AppError> {
        let bill = self.load(actor.tenant_id, id).await?;
        Self::require_bill_role(&actor, bill.bill_type)?;
        if actor.role != Role::Admin {
            return Err(AppError::Forbidden);
        }
        if let Some(warehouse_id) = bill.warehouse_id {
            self.require_warehouse_write(&actor, warehouse_id).await?;
        }
        if let Some(target) = bill.target_warehouse_id {
            self.require_warehouse_write(&actor, target).await?;
        }
        if let Some(transit) = bill.transit_warehouse_id {
            self.require_warehouse_write(&actor, transit).await?;
        }
        let reversed = self
            .repository
            .reverse_execute(actor.tenant_id, id, actor.user_id, idempotency_key)
            .await?;
        Ok(stock_bill_dto(&reversed))
    }

    /// Second stage of an in-transit transfer: confirm arrival at the target
    /// warehouse and optionally write off the transit shortage.
    pub async fn receive(
        &self,
        actor: ActorContext,
        id: StockBillId,
        request: ReceiveTransitRequest,
        idempotency_key: &str,
    ) -> Result<StockBillDto, AppError> {
        let bill = self.load(actor.tenant_id, id).await?;
        Self::require_bill_role(&actor, bill.bill_type)?;
        if !bill.is_in_transit() {
            return Err(AppError::validation("只有在途调拨单可以确认到货"));
        }
        if !matches!(
            bill.status,
            StockBillStatus::Approved | StockBillStatus::Executing | StockBillStatus::Closed
        ) {
            // Closed is allowed through to the repository so an idempotent
            // replay of the final receipt key can return its original result;
            // the repository rejects every other new key on a closed bill.
            return Err(AppError::from(DomainError::InvalidState {
                actual: bill.status.as_str().into(),
                expected: "approved 或 executing".into(),
            }));
        }
        let transit = bill
            .transit_warehouse_id
            .ok_or_else(|| AppError::validation("在途调拨缺少在途仓"))?;
        let target = bill
            .target_warehouse_id
            .ok_or_else(|| AppError::validation("调拨单缺少目标仓库"))?;
        self.require_warehouse_write(&actor, transit).await?;
        self.require_warehouse_write(&actor, target).await?;
        let expected_version = bill.version;
        let release_reason = if request.release_expired {
            if !actor.role.can_manage_inventory() {
                return Err(AppError::Forbidden);
            }
            Some(
                request
                    .release_reason
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| AppError::validation("过期批次放行必须填写原因"))?
                    .to_string(),
            )
        } else {
            None
        };
        let command = ReceiveTransitBill {
            bill_id: id,
            lines: request
                .lines
                .into_iter()
                .map(|line| {
                    Ok(ExecuteStockBillLine {
                        detail_id: line.detail_id.into(),
                        quantity: line.quantity.parse::<Qty4>()?,
                        cost_layer_id: line.cost_layer_id.map(CostLayerId::from),
                    })
                })
                .collect::<Result<Vec<_>, AppError>>()?,
            shortage: request.shortage,
            idempotency_key: idempotency_key.into(),
            release_expired: request.release_expired,
        };
        let bill = self
            .repository
            .receive_transit(actor.tenant_id, command)
            .await?;
        if let Some(reason) = release_reason.filter(|_| bill.version > expected_version) {
            self.audit
                .append(
                    AuditLogId::new(),
                    Some(actor.tenant_id),
                    Some(actor.user_id),
                    "stock.expired_release",
                    "stock_bill",
                    Some(&id.to_string()),
                    serde_json::json!({
                        "bill_no": bill.bill_no,
                        "stage": "receive_transit",
                        "reason": reason,
                    }),
                )
                .await
                .map_err(AppError::from)?;
        }
        Ok(stock_bill_dto(&bill))
    }

    pub async fn count_policy(&self, actor: ActorContext) -> Result<CountPolicyDto, AppError> {
        let policy = self.repository.count_policy(actor.tenant_id).await?;
        Ok(CountPolicyDto {
            freeze_mode: policy.freeze_mode.as_str().into(),
            gain_cost_method: policy.gain_cost_method.as_str().into(),
        })
    }

    pub async fn recount(
        &self,
        actor: ActorContext,
        id: StockBillId,
    ) -> Result<RecountStockBillResponse, AppError> {
        let bill = self.load(actor.tenant_id, id).await?;
        Self::require_bill_role(&actor, bill.bill_type)?;
        let warehouse_id = bill
            .warehouse_id
            .ok_or_else(|| AppError::validation("盘点单缺少仓库"))?;
        self.require_warehouse_write(&actor, warehouse_id).await?;
        let (bill, changes) = self.repository.recount_check(actor.tenant_id, id).await?;
        if !changes.is_empty() {
            self.audit
                .append(
                    AuditLogId::new(),
                    Some(actor.tenant_id),
                    Some(actor.user_id),
                    "stock.check_recount",
                    "stock_bill",
                    Some(&id.to_string()),
                    serde_json::json!({
                        "bill_no": bill.bill_no,
                        "changes": changes.iter().map(|line| serde_json::json!({
                            "detail_id": line.detail_id.to_string(),
                            "line_no": line.line_no,
                            "previous_quantity": line.previous_quantity.to_string(),
                            "current_quantity": line.current_quantity.to_string(),
                            "expire_date": line.expire_date,
                        })).collect::<Vec<_>>(),
                    }),
                )
                .await
                .map_err(AppError::from)?;
        }
        Ok(RecountStockBillResponse {
            bill: stock_bill_dto(&bill),
            changes: changes
                .into_iter()
                .map(|line| RecountLineDto {
                    detail_id: line.detail_id.as_uuid(),
                    line_no: line.line_no,
                    previous_quantity: line.previous_quantity.to_string(),
                    current_quantity: line.current_quantity.to_string(),
                    expire_date: line.expire_date,
                })
                .collect(),
        })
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
        let transit_allowed = bill.transit_warehouse_id.is_none_or(readable);
        if !source_allowed || !target_allowed || !transit_allowed {
            return Err(AppError::Forbidden);
        }
        Ok(stock_bill_dto(&bill))
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        query: StockBillListQuery,
        page: bool,
    ) -> Result<Page<StockBillListItemDto>, AppError> {
        let pagination = if page {
            pagination(query.limit, query.offset)?
        } else {
            if query.limit.is_some() || query.offset.is_some() {
                return Err(AppError::validation("导出不接受分页参数"));
            }
            Pagination {
                limit: i64::MAX,
                offset: 0,
            }
        };
        let filter = self.list_filter(query)?;
        let access = self
            .warehouses
            .effective_access(actor.tenant_id, actor.user_id, actor.role)
            .await?;
        let readable: BTreeSet<_> = access
            .into_iter()
            .filter(|item| item.effective_read())
            .map(|item| item.warehouse_id)
            .collect();
        if let Some(warehouse_id) = filter.warehouse_id
            && !readable.contains(&warehouse_id)
        {
            return Err(AppError::Forbidden);
        }
        if readable.is_empty() {
            return Ok(Page::new(
                Vec::new(),
                0,
                pagination.limit,
                pagination.offset,
            ));
        }
        let result = self
            .repository
            .list(actor.tenant_id, &readable, filter, pagination)
            .await?;
        let items = result.items.iter().map(stock_bill_list_item_dto).collect();
        Ok(Page::new(
            items,
            result.total,
            pagination.limit,
            pagination.offset,
        ))
    }

    fn list_filter(&self, query: StockBillListQuery) -> Result<StockBillFilter, AppError> {
        let bill_type = query
            .bill_type
            .as_deref()
            .map(StockBillType::parse)
            .transpose()?;
        let status = query
            .status
            .as_deref()
            .map(|value| {
                StockBillStatus::parse(value)
                    .ok_or_else(|| AppError::validation(format!("未知库存单据状态: {value}")))
            })
            .transpose()?;
        let parse_id = |value: Option<String>, label: &str| {
            value
                .map(|value| {
                    value
                        .parse::<uuid::Uuid>()
                        .map_err(|_| AppError::validation(format!("{label} ID 格式无效")))
                })
                .transpose()
        };
        let date_from = query
            .date_from
            .as_deref()
            .map(parse_date_start)
            .transpose()?;
        let date_to = query.date_to.as_deref().map(parse_date_end).transpose()?;
        if let (Some(from), Some(to)) = (date_from, date_to)
            && from > to
        {
            return Err(AppError::validation("开始日期不能晚于结束日期"));
        }
        Ok(StockBillFilter {
            bill_type,
            status,
            warehouse_id: parse_id(query.warehouse_id, "仓库")?.map(Into::into),
            sku_id: parse_id(query.sku_id, "SKU")?.map(Into::into),
            legacy_order_id: parse_id(query.legacy_order_id, "来源订单")?,
            source_doc_no: query
                .source_doc_no
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            date_from,
            date_to,
        })
    }

    async fn load(&self, tenant_id: TenantId, id: StockBillId) -> Result<StockBill, AppError> {
        self.repository
            .find(tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("库存单据不存在")))
    }
}

fn parse_date_start(value: &str) -> Result<chrono::DateTime<Utc>, AppError> {
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map_err(|_| AppError::validation("date_from 必须为 YYYY-MM-DD"))?;
    Ok(Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0).expect("valid midnight")))
}

fn parse_date_end(value: &str) -> Result<chrono::DateTime<Utc>, AppError> {
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map_err(|_| AppError::validation("date_to 必须为 YYYY-MM-DD"))?;
    let next = date
        .succ_opt()
        .ok_or_else(|| AppError::validation("date_to 超出支持范围"))?;
    Ok(Utc.from_utc_datetime(&next.and_hms_opt(0, 0, 0).expect("valid midnight")))
}

fn stock_bill_list_item_dto(item: &crate::StockBillListItem) -> StockBillListItemDto {
    let bill = &item.bill;
    StockBillListItemDto {
        id: bill.id.as_uuid(),
        bill_type: bill.bill_type.as_str().into(),
        bill_no: bill.bill_no.clone(),
        status: bill.status.as_str().into(),
        bill_date: bill.bill_date,
        warehouse_id: bill.warehouse_id.map(|id| id.as_uuid()),
        target_warehouse_id: bill.target_warehouse_id.map(|id| id.as_uuid()),
        transit_warehouse_id: bill.transit_warehouse_id.map(|id| id.as_uuid()),
        source_bill_id: bill.source_bill_id.map(|id| id.as_uuid()),
        legacy_order_id: bill.legacy_order_id,
        source_doc_no: bill.source_doc_no.clone(),
        reason: bill.reason.clone(),
        responsible_employee_id: bill.responsible_employee_id.map(|id| id.as_uuid()),
        version: bill.version,
        detail_count: item.detail_count,
        total_amount: item.total_amount.to_string(),
        total_cost_amount: item.total_cost_amount.to_string(),
        created_at: bill.created_at,
        updated_at: bill.updated_at,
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
        transit_warehouse_id: bill.transit_warehouse_id.map(|id| id.as_uuid()),
        source_bill_id: bill.source_bill_id.map(|id| id.as_uuid()),
        legacy_order_id: bill.legacy_order_id,
        source_doc_no: bill.source_doc_no.clone(),
        reason: bill.reason.clone(),
        responsible_employee_id: bill.responsible_employee_id.map(|id| id.as_uuid()),
        version: bill.version,
        created_at: bill.created_at,
        updated_at: bill.updated_at,
        details: bill
            .details
            .iter()
            .map(|line| StockBillDetailDto {
                id: line.id.as_uuid(),
                line_no: line.line_no,
                sku_id: line.sku_id.as_uuid(),
                batch_no: line.batch_no.clone(),
                expire_date: line.expire_date,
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
