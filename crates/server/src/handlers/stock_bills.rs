use axum::{
    Json,
    extract::{Extension, Path, State},
};
use jxc_contracts::*;
use jxc_domain::StockBillId;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok},
    state::AppState,
};

pub async fn create_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<CreateStockBillRequest>,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let dto = state
        .stock_bills
        .create(context.actor, request, &key)
        .await?;
    ok(dto)
}

pub async fn get_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state.stock_bills.get(context.actor, id).await?)
}

pub async fn submit_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state.stock_bills.submit(context.actor, id, &key).await?)
}

pub async fn approve_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state.stock_bills.approve(context.actor, id, &key).await?)
}

pub async fn void_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state.stock_bills.void(context.actor, id, &key).await?)
}

pub async fn execute_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<ExecuteStockBillRequest>,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state
        .stock_bills
        .execute(context.actor, id, request, &key)
        .await?)
}

fn parse_id(value: &str) -> Result<StockBillId, ApiErrorResponse> {
    value
        .parse::<uuid::Uuid>()
        .map(StockBillId::from)
        .map_err(|_| ApiErrorResponse::from(jxc_application::AppError::validation("单据 ID 无效")))
}
