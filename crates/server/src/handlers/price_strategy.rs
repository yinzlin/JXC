use axum::{
    Json,
    extract::{Extension, Path, Query, State},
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
pub struct PriceStrategyQuery {
    pub kind: Option<String>,
    pub product_id: Option<String>,
    pub sku_id: Option<String>,
    pub partner_id: Option<String>,
}

fn actor(context: &AuthContext) -> jxc_application::ActorContext {
    context.actor
}

pub async fn list_price_strategies(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<PriceStrategyQuery>,
) -> Result<Json<ApiResponse<Vec<PriceStrategyDto>>>, ApiErrorResponse> {
    let items = state
        .price_strategy
        .list(
            actor(&context),
            query.kind,
            query.product_id,
            query.sku_id,
            query.partner_id,
        )
        .await?;
    ok(items)
}

pub async fn create_price_strategy(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<CreatePriceStrategyRequest>,
) -> Result<Json<ApiResponse<PriceStrategyDto>>, ApiErrorResponse> {
    let dto = state
        .price_strategy
        .create(actor(&context), request, &key)
        .await?;
    ok(dto)
}

pub async fn update_price_strategy(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<UpdatePriceStrategyRequest>,
) -> Result<Json<ApiResponse<PriceStrategyDto>>, ApiErrorResponse> {
    let dto = state
        .price_strategy
        .update(actor(&context), id, request, &key)
        .await?;
    ok(dto)
}

pub async fn delete_price_strategy(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
) -> Result<Json<ApiResponse<()>>, ApiErrorResponse> {
    state
        .price_strategy
        .delete(actor(&context), id, &key)
        .await?;
    ok(())
}
