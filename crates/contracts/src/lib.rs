mod accounting_periods;
mod attributes;
mod auth;
mod boms;
mod costing_method_changes;
mod expiry_notifications;
mod external_mappings;
mod food;
mod foundation;
mod goods;
mod import;
mod import_batches;
mod inventory;
mod master_data;
mod master_data_audit;
mod month_end_closings;
mod opening;
mod orders;
mod price_lists;
mod price_strategy;
mod product_sku_bindings;
mod reconciliation_inspection;
mod serial_numbers;
mod stock_bills;
mod stock_ledger;
mod stock_reconciliation;
mod stock_reservations;

pub use accounting_periods::*;
pub use attributes::*;
pub use auth::*;
pub use boms::*;
pub use costing_method_changes::*;
pub use expiry_notifications::*;
pub use external_mappings::*;
pub use food::*;
pub use foundation::*;
pub use goods::*;
pub use import::*;
pub use import_batches::*;
pub use inventory::*;
pub use jxc_domain::{DictionaryType, EmployeeRole, FoodCapabilities, OpeningBalanceKind};
pub use master_data::*;
pub use master_data_audit::*;
pub use month_end_closings::*;
pub use opening::*;
pub use orders::*;
pub use price_lists::*;
pub use price_strategy::*;
pub use product_sku_bindings::*;
pub use reconciliation_inspection::*;
pub use serial_numbers::*;
pub use stock_bills::*;
pub use stock_ledger::*;
pub use stock_reconciliation::*;
pub use stock_reservations::*;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiResponse<T> {
    pub data: T,
}

impl<T> ApiResponse<T> {
    pub fn new(data: T) -> Self {
        Self { data }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiError {
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: i64,
    pub limit: i64,
    pub offset: i64,
}

impl<T> Page<T> {
    pub fn new(items: Vec<T>, total: i64, limit: i64, offset: i64) -> Self {
        Self {
            items,
            total,
            limit,
            offset,
        }
    }
}
