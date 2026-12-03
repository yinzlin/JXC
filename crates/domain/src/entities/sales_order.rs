use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{
    DomainError, DomainEvent, EventLine, PartnerId, ProductId, ProductUnit, SalesOrderId,
    SalesOrderLineId, TenantId, UnitSnapshot, WarehouseId, validate_input_quantity,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SalesOrderStatus {
    Draft,
    Submitted,
    PartiallyShipped,
    Completed,
    Cancelled,
}

impl SalesOrderStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Submitted => "submitted",
            Self::PartiallyShipped => "partially_shipped",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SalesOrderLine {
    pub id: SalesOrderLineId,
    pub product_id: ProductId,
    pub quantity: Decimal,
    pub shipped_quantity: Decimal,
    pub unit_price: Decimal,
    pub unit_id: Option<crate::ProductUnitId>,
    pub unit_name_snapshot: String,
    pub unit_factor: Decimal,
    pub base_quantity: Decimal,
    pub shipped_base_quantity: Decimal,
    pub partner_product_name: Option<String>,
    pub partner_product_code: Option<String>,
}

impl SalesOrderLine {
    pub fn new(
        product_id: ProductId,
        quantity: Decimal,
        unit_price: Decimal,
    ) -> Result<Self, DomainError> {
        if quantity <= Decimal::ZERO {
            return Err(DomainError::validation("销售数量必须大于 0"));
        }
        if unit_price < Decimal::ZERO {
            return Err(DomainError::validation("销售单价不能小于 0"));
        }
        let unit = UnitSnapshot::legacy("基准单位");
        let base_quantity = unit.convert(quantity)?;
        Ok(Self {
            id: SalesOrderLineId::new(),
            product_id,
            quantity,
            shipped_quantity: Decimal::ZERO,
            unit_price,
            unit_id: None,
            unit_name_snapshot: unit.name,
            unit_factor: unit.factor,
            base_quantity,
            shipped_base_quantity: Decimal::ZERO,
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
        self.quantity - self.shipped_quantity
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SalesOrder {
    pub id: SalesOrderId,
    pub tenant_id: TenantId,
    pub order_no: String,
    pub customer_id: PartnerId,
    pub warehouse_id: WarehouseId,
    pub status: SalesOrderStatus,
    pub lines: Vec<SalesOrderLine>,
    pub total_amount: Decimal,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct ShipmentLine {
    pub line_id: SalesOrderLineId,
    pub quantity: Decimal,
}

impl SalesOrder {
    pub fn new(
        tenant_id: TenantId,
        order_no: String,
        customer_id: PartnerId,
        warehouse_id: WarehouseId,
        lines: Vec<SalesOrderLine>,
    ) -> Result<Self, DomainError> {
        if lines.is_empty() {
            return Err(DomainError::validation("销售单至少需要一条明细"));
        }
        let total_amount = lines.iter().try_fold(Decimal::ZERO, |total, line| {
            line.quantity
                .checked_mul(line.unit_price)
                .and_then(|amount| total.checked_add(amount))
                .ok_or_else(|| DomainError::validation("销售金额超出范围"))
        })?;
        let now = Utc::now();
        Ok(Self {
            id: SalesOrderId::new(),
            tenant_id,
            order_no,
            customer_id,
            warehouse_id,
            status: SalesOrderStatus::Draft,
            lines,
            total_amount,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn submit(&mut self) -> Result<(), DomainError> {
        if self.status != SalesOrderStatus::Draft {
            return Err(DomainError::InvalidState {
                actual: self.status.as_str().into(),
                expected: "draft".into(),
            });
        }
        self.status = SalesOrderStatus::Submitted;
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn cancel(&mut self) -> Result<(), DomainError> {
        match self.status {
            SalesOrderStatus::Draft | SalesOrderStatus::Submitted => {
                self.status = SalesOrderStatus::Cancelled;
                self.updated_at = Utc::now();
                Ok(())
            }
            _ => Err(DomainError::InvalidState {
                actual: self.status.as_str().into(),
                expected: "draft 或 submitted".into(),
            }),
        }
    }

    pub fn ship(&mut self, shipments: &[ShipmentLine]) -> Result<DomainEvent, DomainError> {
        if !matches!(
            self.status,
            SalesOrderStatus::Submitted | SalesOrderStatus::PartiallyShipped
        ) {
            return Err(DomainError::InvalidState {
                actual: self.status.as_str().into(),
                expected: "submitted 或 partially_shipped".into(),
            });
        }
        if shipments.is_empty() {
            return Err(DomainError::validation("出库明细不能为空"));
        }

        let mut lines = self.lines.clone();
        let mut shipped_lines = Vec::with_capacity(shipments.len());
        for shipment in shipments {
            if shipment.quantity <= Decimal::ZERO {
                return Err(DomainError::validation("出库数量必须大于 0"));
            }
            validate_input_quantity(shipment.quantity)?;
            let line = lines
                .iter_mut()
                .find(|line| line.id == shipment.line_id)
                .ok_or_else(|| DomainError::not_found("销售单明细不存在"))?;
            if shipment.quantity > line.remaining() {
                return Err(DomainError::Validation(format!(
                    "商品 {} 本次出库数量超过可出库数量",
                    line.product_id
                )));
            }
            line.shipped_quantity = line
                .shipped_quantity
                .checked_add(shipment.quantity)
                .ok_or_else(|| DomainError::validation("累计出库数量超出范围"))?;
            line.shipped_base_quantity = line
                .shipped_base_quantity
                .checked_add(line.unit_snapshot().convert(shipment.quantity)?)
                .ok_or_else(|| DomainError::validation("累计出库基准数量超出范围"))?;
            shipped_lines.push(EventLine {
                product_id: line.product_id,
                line_id: Some(line.id.to_string()),
                quantity: shipment.quantity.to_string(),
            });
        }

        self.lines = lines;
        self.status = if self.lines.iter().all(|line| line.remaining().is_zero()) {
            SalesOrderStatus::Completed
        } else {
            SalesOrderStatus::PartiallyShipped
        };
        self.updated_at = Utc::now();
        Ok(DomainEvent::SalesShipped {
            tenant_id: self.tenant_id,
            order_id: self.id,
            warehouse_id: self.warehouse_id,
            lines: shipped_lines,
            occurred_at: self.updated_at,
        })
    }
}
