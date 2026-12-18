mod accounting_periods;
mod attributes;
mod auth;
mod boms;
mod costing_method_changes;
mod expiry_notifications;
mod external_mappings;
mod foundation;
mod goods;
mod import_batches;
mod inventory;
mod master_data;
mod master_data_audit;
mod month_end_closings;
mod opening;
mod orders;
mod price_lists;
mod price_strategy;
mod reconciliation_inspection;
mod scale;
mod serial_numbers;
mod stock_bills;
mod stock_ledger;
mod stock_reservations;

pub use accounting_periods::*;
pub use attributes::*;
pub use auth::*;
pub use boms::*;
pub use costing_method_changes::*;
pub use expiry_notifications::*;
pub use external_mappings::*;
pub use foundation::*;
pub use goods::*;
pub use import_batches::*;
pub use inventory::*;
pub use master_data::*;
pub use master_data_audit::*;
pub use month_end_closings::*;
pub use opening::*;
pub use orders::*;
pub use price_lists::*;
pub use price_strategy::*;
pub use reconciliation_inspection::*;
pub use scale::*;
pub use serial_numbers::*;
pub use stock_bills::*;
pub use stock_ledger::*;
pub use stock_reservations::*;

use crate::error::ApiErrorResponse;
use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};

#[derive(Debug, Clone)]
pub struct IdempotencyKey(pub String);

impl<S> FromRequestParts<S> for IdempotencyKey
where
    S: Send + Sync,
{
    type Rejection = ApiErrorResponse;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let value = parts
            .headers
            .get(header::HeaderName::from_static("idempotency-key"))
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
            .filter(|value| (8..=128).contains(&value.len()))
            .ok_or_else(|| {
                ApiErrorResponse::from(jxc_application::AppError::Domain(
                    jxc_domain::DomainError::validation("Idempotency-Key 长度必须为 8-128 个字符"),
                ))
            })?;
        Ok(Self(value.to_string()))
    }
}

pub fn ok<T>(data: T) -> Result<axum::Json<jxc_contracts::ApiResponse<T>>, ApiErrorResponse> {
    Ok(axum::Json(jxc_contracts::ApiResponse::new(data)))
}

pub fn ok_page<T>(
    page: jxc_domain::Page<T>,
    limit: i64,
    offset: i64,
) -> Result<axum::Json<jxc_contracts::ApiResponse<jxc_contracts::Page<T>>>, ApiErrorResponse> {
    ok(jxc_contracts::Page::new(
        page.items, page.total, limit, offset,
    ))
}
