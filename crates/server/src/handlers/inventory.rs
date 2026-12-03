use axum::{
    Json,
    extract::{Extension, Query, State},
};
use jxc_application::ActorContext;
use jxc_contracts::*;
use jxc_domain::{ProductId, WarehouseId};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok, ok_page},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct InventoryQuery {
    pub warehouse_id: Option<Uuid>,
    pub product_id: Option<Uuid>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

fn actor(context: &AuthContext) -> ActorContext {
    context.actor
}

pub async fn list_stock_balances(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<InventoryQuery>,
) -> Result<Json<ApiResponse<Page<StockBalanceDto>>>, ApiErrorResponse> {
    ok_page(
        state
            .inventory
            .list_balances(
                actor(&context),
                query.warehouse_id.map(WarehouseId::from),
                query.product_id.map(ProductId::from),
                query.limit,
                query.offset,
            )
            .await
            .map_err(ApiErrorResponse::from)?,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
}

pub async fn list_stock_movements(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<InventoryQuery>,
) -> Result<Json<ApiResponse<Page<StockMovementDto>>>, ApiErrorResponse> {
    ok_page(
        state
            .inventory
            .list_movements(
                actor(&context),
                query.warehouse_id.map(WarehouseId::from),
                query.product_id.map(ProductId::from),
                query.limit,
                query.offset,
            )
            .await
            .map_err(ApiErrorResponse::from)?,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
}

pub async fn adjust_stock(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<AdjustStockRequest>,
) -> Result<Json<ApiResponse<StockBalanceDto>>, ApiErrorResponse> {
    ok(state
        .inventory
        .adjust(actor(&context), request, idempotency_key.as_str())
        .await
        .map_err(ApiErrorResponse::from)?)
}
