use axum::{
    Json,
    extract::{Extension, Query, State},
};
use jxc_contracts::*;
use serde::Deserialize;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct SerialNumberQuery {
    pub sku_id: Option<String>,
    pub warehouse_id: Option<String>,
    pub status: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

fn actor(context: &AuthContext) -> jxc_application::ActorContext {
    context.actor
}

pub async fn list_serial_numbers(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<SerialNumberQuery>,
) -> Result<Json<ApiResponse<Page<SerialNumberDto>>>, ApiErrorResponse> {
    ok(state
        .serial_numbers
        .list(
            actor(&context),
            query.sku_id.as_deref(),
            query.warehouse_id.as_deref(),
            query.status.as_deref(),
            query.limit,
            query.offset,
        )
        .await?)
}

pub async fn register_serial_numbers(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<RegisterSerialNumbersRequest>,
) -> Result<Json<ApiResponse<Vec<SerialNumberDto>>>, ApiErrorResponse> {
    ok(state
        .serial_numbers
        .register(actor(&context), request)
        .await?)
}

pub async fn issue_serial_numbers(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<IssueSerialNumbersRequest>,
) -> Result<Json<ApiResponse<Vec<SerialNumberDto>>>, ApiErrorResponse> {
    ok(state.serial_numbers.issue(actor(&context), request).await?)
}

pub async fn return_serial_numbers(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<ReturnSerialNumbersRequest>,
) -> Result<Json<ApiResponse<Vec<SerialNumberDto>>>, ApiErrorResponse> {
    ok(state
        .serial_numbers
        .return_to_stock(actor(&context), request)
        .await?)
}
