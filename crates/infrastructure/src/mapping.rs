use jxc_domain::*;

use crate::error::InfraError;

pub fn parse_role(value: &str) -> Result<Role, InfraError> {
    match value {
        "admin" => Ok(Role::Admin),
        "warehouse" => Ok(Role::Warehouse),
        "sales" => Ok(Role::Sales),
        "purchaser" => Ok(Role::Purchaser),
        _ => Err(InfraError::message(format!("未知角色: {value}"))),
    }
}

pub fn parse_alias_source(value: &str) -> Result<AliasSource, InfraError> {
    match value {
        "manual" => Ok(AliasSource::Manual),
        "rename" => Ok(AliasSource::Rename),
        _ => Err(InfraError::message(format!("未知别名来源: {value}"))),
    }
}

pub fn parse_alias_type(value: &str) -> Result<AliasType, InfraError> {
    match value {
        "name" => Ok(AliasType::Name),
        "code" => Ok(AliasType::Code),
        _ => Err(InfraError::message(format!("未知别名类型: {value}"))),
    }
}

pub fn parse_partner_role(value: &str) -> Result<PartnerRole, InfraError> {
    match value {
        "customer" => Ok(PartnerRole::Customer),
        "supplier" => Ok(PartnerRole::Supplier),
        _ => Err(InfraError::message(format!("未知往来单位角色: {value}"))),
    }
}

pub fn parse_partner_kind(value: &str) -> Result<PartnerKind, InfraError> {
    match value {
        "customer" => Ok(PartnerKind::Customer),
        "supplier" => Ok(PartnerKind::Supplier),
        _ => Err(InfraError::message(format!("未知往来单位类型: {value}"))),
    }
}

pub fn parse_purchase_status(value: &str) -> Result<PurchaseOrderStatus, InfraError> {
    match value {
        "draft" => Ok(PurchaseOrderStatus::Draft),
        "submitted" => Ok(PurchaseOrderStatus::Submitted),
        "partially_received" => Ok(PurchaseOrderStatus::PartiallyReceived),
        "completed" => Ok(PurchaseOrderStatus::Completed),
        "cancelled" => Ok(PurchaseOrderStatus::Cancelled),
        "closed_short" => Ok(PurchaseOrderStatus::ClosedShort),
        _ => Err(InfraError::message(format!("未知采购单状态: {value}"))),
    }
}

pub fn parse_sales_status(value: &str) -> Result<SalesOrderStatus, InfraError> {
    match value {
        "draft" => Ok(SalesOrderStatus::Draft),
        "submitted" => Ok(SalesOrderStatus::Submitted),
        "partially_shipped" => Ok(SalesOrderStatus::PartiallyShipped),
        "completed" => Ok(SalesOrderStatus::Completed),
        "cancelled" => Ok(SalesOrderStatus::Cancelled),
        _ => Err(InfraError::message(format!("未知销售单状态: {value}"))),
    }
}

pub fn parse_movement_type(value: &str) -> Result<MovementType, InfraError> {
    match value {
        "purchase_receipt" => Ok(MovementType::PurchaseReceipt),
        "sales_shipment" => Ok(MovementType::SalesShipment),
        "adjustment_in" => Ok(MovementType::AdjustmentIn),
        "adjustment_out" => Ok(MovementType::AdjustmentOut),
        _ => Err(InfraError::message(format!("未知库存变动类型: {value}"))),
    }
}
