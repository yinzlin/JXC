use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{
    DomainError, ProductId, StockMovementId, StockQuantity, TenantId, UnitSnapshot, WarehouseId,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MovementType {
    PurchaseReceipt,
    SalesShipment,
    AdjustmentIn,
    AdjustmentOut,
}

impl MovementType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PurchaseReceipt => "purchase_receipt",
            Self::SalesShipment => "sales_shipment",
            Self::AdjustmentIn => "adjustment_in",
            Self::AdjustmentOut => "adjustment_out",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StockBalance {
    pub tenant_id: TenantId,
    pub warehouse_id: WarehouseId,
    pub product_id: ProductId,
    pub quantity: Decimal,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StockMovement {
    pub id: StockMovementId,
    pub tenant_id: TenantId,
    pub warehouse_id: WarehouseId,
    pub product_id: ProductId,
    pub movement_type: MovementType,
    pub quantity: Decimal,
    pub input_quantity: Decimal,
    pub unit_id: Option<crate::ProductUnitId>,
    pub unit_name_snapshot: String,
    pub unit_factor: Decimal,
    pub balance_after: Decimal,
    pub reference_type: String,
    pub reference_id: String,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl StockMovement {
    /// 构造库存流水；参数与持久化字段一一对应，保持调用点直观。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tenant_id: TenantId,
        warehouse_id: WarehouseId,
        product_id: ProductId,
        movement_type: MovementType,
        quantity: Decimal,
        balance_after: Decimal,
        reference_type: String,
        reference_id: String,
        note: Option<String>,
    ) -> Result<Self, DomainError> {
        if quantity <= Decimal::ZERO {
            return Err(DomainError::validation("库存变动数量必须大于 0"));
        }
        if balance_after < Decimal::ZERO {
            return Err(DomainError::Validation("库存余额不能小于 0".into()));
        }
        let unit = UnitSnapshot::legacy("基准单位");
        Ok(Self {
            id: StockMovementId::new(),
            tenant_id,
            warehouse_id,
            product_id,
            movement_type,
            quantity,
            input_quantity: quantity,
            unit_id: None,
            unit_name_snapshot: unit.name,
            unit_factor: unit.factor,
            balance_after,
            reference_type,
            reference_id,
            note,
            created_at: Utc::now(),
        })
    }

    /// 构造带单位快照的库存流水。
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_stock_quantity(
        tenant_id: TenantId,
        warehouse_id: WarehouseId,
        product_id: ProductId,
        movement_type: MovementType,
        quantity: StockQuantity,
        balance_after: Decimal,
        reference_type: String,
        reference_id: String,
        note: Option<String>,
    ) -> Result<Self, DomainError> {
        if quantity.base_quantity <= Decimal::ZERO {
            return Err(DomainError::validation("库存变动基准数量必须大于 0"));
        }
        if quantity.input_quantity <= Decimal::ZERO {
            return Err(DomainError::validation("库存变动输入数量必须大于 0"));
        }
        if balance_after < Decimal::ZERO {
            return Err(DomainError::Validation("库存余额不能小于 0".into()));
        }
        Ok(Self {
            id: StockMovementId::new(),
            tenant_id,
            warehouse_id,
            product_id,
            movement_type,
            quantity: quantity.base_quantity,
            input_quantity: quantity.input_quantity,
            unit_id: quantity.unit.unit_id,
            unit_name_snapshot: quantity.unit.name,
            unit_factor: quantity.unit.factor,
            balance_after,
            reference_type,
            reference_id,
            note,
            created_at: Utc::now(),
        })
    }
}
