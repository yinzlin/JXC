use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{
    DomainError, DomainEvent, EventLine, PartnerId, ProductId, ProductUnit, PurchaseOrderId,
    PurchaseOrderLineId, TenantId, UnitSnapshot, UserId, WarehouseId, validate_input_quantity,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PurchaseOrderStatus {
    Draft,
    Submitted,
    PartiallyReceived,
    Completed,
    Cancelled,
    /// Closed by an authorized user with unreceived quantities retained as
    /// a permanent short-receipt difference. No further receipts are allowed.
    ClosedShort,
}

impl PurchaseOrderStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Submitted => "submitted",
            Self::PartiallyReceived => "partially_received",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::ClosedShort => "closed_short",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PurchaseOrderLine {
    pub id: PurchaseOrderLineId,
    pub product_id: ProductId,
    pub quantity: Decimal,
    pub received_quantity: Decimal,
    pub unit_price: Decimal,
    pub unit_id: Option<crate::ProductUnitId>,
    pub unit_name_snapshot: String,
    pub unit_factor: Decimal,
    pub base_quantity: Decimal,
    pub received_base_quantity: Decimal,
    pub partner_product_name: Option<String>,
    pub partner_product_code: Option<String>,
}

impl PurchaseOrderLine {
    pub fn new(
        product_id: ProductId,
        quantity: Decimal,
        unit_price: Decimal,
    ) -> Result<Self, DomainError> {
        if quantity <= Decimal::ZERO {
            return Err(DomainError::validation("采购数量必须大于 0"));
        }
        if unit_price < Decimal::ZERO {
            return Err(DomainError::validation("采购单价不能小于 0"));
        }
        let unit = UnitSnapshot::legacy("基准单位");
        let base_quantity = unit.convert(quantity)?;
        Ok(Self {
            id: PurchaseOrderLineId::new(),
            product_id,
            quantity,
            received_quantity: Decimal::ZERO,
            unit_price,
            unit_id: None,
            unit_name_snapshot: unit.name,
            unit_factor: unit.factor,
            base_quantity,
            received_base_quantity: Decimal::ZERO,
            partner_product_name: None,
            partner_product_code: None,
        })
    }

    pub fn with_unit(
        product_id: ProductId,
        quantity: Decimal,
        unit_price: Decimal,
        unit: &ProductUnit,
        partner_product_name: Option<String>,
        partner_product_code: Option<String>,
    ) -> Result<Self, DomainError> {
        let mut line = Self::new(product_id, quantity, unit_price)?;
        let snapshot = unit.snapshot();
        line.base_quantity = snapshot.convert(quantity)?;
        line.unit_id = snapshot.unit_id;
        line.unit_name_snapshot = snapshot.name;
        line.unit_factor = snapshot.factor;
        line.partner_product_name = partner_product_name;
        line.partner_product_code = partner_product_code;
        Ok(line)
    }

    pub fn unit_snapshot(&self) -> UnitSnapshot {
        UnitSnapshot {
            unit_id: self.unit_id,
            name: self.unit_name_snapshot.clone(),
            factor: self.unit_factor,
        }
    }

    pub fn remaining(&self) -> Decimal {
        self.quantity - self.received_quantity
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PurchaseOrder {
    pub id: PurchaseOrderId,
    pub tenant_id: TenantId,
    pub order_no: String,
    pub supplier_id: PartnerId,
    pub warehouse_id: WarehouseId,
    pub status: PurchaseOrderStatus,
    pub lines: Vec<PurchaseOrderLine>,
    pub total_amount: Decimal,
    pub close_reason: Option<String>,
    pub closed_at: Option<DateTime<Utc>>,
    pub closed_by: Option<UserId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct ReceiptLine {
    pub line_id: PurchaseOrderLineId,
    pub quantity: Decimal,
}

impl PurchaseOrder {
    pub fn new(
        tenant_id: TenantId,
        order_no: String,
        supplier_id: PartnerId,
        warehouse_id: WarehouseId,
        lines: Vec<PurchaseOrderLine>,
    ) -> Result<Self, DomainError> {
        if lines.is_empty() {
            return Err(DomainError::validation("采购单至少需要一条明细"));
        }
        let total_amount = lines.iter().try_fold(Decimal::ZERO, |total, line| {
            line.quantity
                .checked_mul(line.unit_price)
                .and_then(|amount| total.checked_add(amount))
                .ok_or_else(|| DomainError::validation("采购金额超出范围"))
        })?;
        let now = Utc::now();
        Ok(Self {
            id: PurchaseOrderId::new(),
            tenant_id,
            order_no,
            supplier_id,
            warehouse_id,
            status: PurchaseOrderStatus::Draft,
            lines,
            total_amount,
            close_reason: None,
            closed_at: None,
            closed_by: None,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn submit(&mut self) -> Result<(), DomainError> {
        if self.status != PurchaseOrderStatus::Draft {
            return Err(DomainError::InvalidState {
                actual: self.status.as_str().into(),
                expected: "draft".into(),
            });
        }
        self.status = PurchaseOrderStatus::Submitted;
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn cancel(&mut self) -> Result<(), DomainError> {
        match self.status {
            PurchaseOrderStatus::Draft | PurchaseOrderStatus::Submitted => {
                self.status = PurchaseOrderStatus::Cancelled;
                self.updated_at = Utc::now();
                Ok(())
            }
            _ => Err(DomainError::InvalidState {
                actual: self.status.as_str().into(),
                expected: "draft 或 submitted".into(),
            }),
        }
    }

    /// Close an under-received order while preserving every line's ordered,
    /// received and remaining quantities. Only submitted/partially received
    /// orders with an actual positive shortage can be closed this way.
    pub fn close_short(
        &mut self,
        reason: &str,
        operator: UserId,
    ) -> Result<Vec<(PurchaseOrderLineId, Decimal)>, DomainError> {
        if !matches!(
            self.status,
            PurchaseOrderStatus::Submitted | PurchaseOrderStatus::PartiallyReceived
        ) {
            return Err(DomainError::InvalidState {
                actual: self.status.as_str().into(),
                expected: "submitted 或 partially_received".into(),
            });
        }
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(DomainError::validation("短交结案必须填写原因"));
        }
        if reason.chars().count() > 500 {
            return Err(DomainError::validation("短交结案原因不能超过 500 个字符"));
        }
        let shortages: Vec<_> = self
            .lines
            .iter()
            .filter(|line| line.remaining() > Decimal::ZERO)
            .map(|line| (line.id, line.remaining()))
            .collect();
        if shortages.is_empty() {
            return Err(DomainError::validation(
                "订单已全部到货，不能按短交结案；请使用正常完成状态",
            ));
        }
        let now = Utc::now();
        self.status = PurchaseOrderStatus::ClosedShort;
        self.close_reason = Some(reason.to_string());
        self.closed_at = Some(now);
        self.closed_by = Some(operator);
        self.updated_at = now;
        Ok(shortages)
    }

    pub fn receive(&mut self, receipts: &[ReceiptLine]) -> Result<DomainEvent, DomainError> {
        if !matches!(
            self.status,
            PurchaseOrderStatus::Submitted | PurchaseOrderStatus::PartiallyReceived
        ) {
            return Err(DomainError::InvalidState {
                actual: self.status.as_str().into(),
                expected: "submitted 或 partially_received".into(),
            });
        }
        if receipts.is_empty() {
            return Err(DomainError::validation("入库明细不能为空"));
        }

        let mut lines = self.lines.clone();
        let mut received_lines = Vec::with_capacity(receipts.len());
        for receipt in receipts {
            if receipt.quantity <= Decimal::ZERO {
                return Err(DomainError::validation("入库数量必须大于 0"));
            }
            validate_input_quantity(receipt.quantity)?;
            let line = lines
                .iter_mut()
                .find(|line| line.id == receipt.line_id)
                .ok_or_else(|| DomainError::not_found("采购单明细不存在"))?;
            if receipt.quantity > line.remaining() {
                return Err(DomainError::Validation(format!(
                    "商品 {} 本次入库数量超过可入库数量",
                    line.product_id
                )));
            }
            line.received_quantity = line
                .received_quantity
                .checked_add(receipt.quantity)
                .ok_or_else(|| DomainError::validation("累计入库数量超出范围"))?;
            line.received_base_quantity = line
                .received_base_quantity
                .checked_add(line.unit_snapshot().convert(receipt.quantity)?)
                .ok_or_else(|| DomainError::validation("累计入库基准数量超出范围"))?;
            received_lines.push(EventLine {
                product_id: line.product_id,
                line_id: Some(line.id.to_string()),
                quantity: receipt.quantity.to_string(),
            });
        }

        self.lines = lines;
        self.status = if self.lines.iter().all(|line| line.remaining().is_zero()) {
            PurchaseOrderStatus::Completed
        } else {
            PurchaseOrderStatus::PartiallyReceived
        };
        self.updated_at = Utc::now();
        Ok(DomainEvent::PurchaseReceived {
            tenant_id: self.tenant_id,
            order_id: self.id,
            warehouse_id: self.warehouse_id,
            lines: received_lines,
            occurred_at: self.updated_at,
        })
    }
}
