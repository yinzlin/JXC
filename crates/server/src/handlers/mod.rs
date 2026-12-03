mod auth;
mod foundation;
mod inventory;
mod master_data;
mod opening;
mod orders;
mod price_strategy;
mod scale;

pub use auth::*;
pub use foundation::*;
pub use inventory::*;
pub use master_data::*;
pub use opening::*;
pub use orders::*;
pub use price_strategy::*;
pub use scale::*;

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
