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
pub struct PriceListQuery {
    pub kind: Option<String>,
    pub active: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

fn actor(context: &AuthContext) -> jxc_application::ActorContext {
    context.actor
}

pub async fn list_price_lists(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<PriceListQuery>,
) -> Result<Json<ApiResponse<Page<PriceListDto>>>, ApiErrorResponse> {
    ok(state
        .price_lists
        .list(
            actor(&context),
            query.kind,
            query.active,
            query.limit,
            query.offset,
        )
        .await?)
}

pub async fn get_price_list(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<PriceListDto>>, ApiErrorResponse> {
    ok(state.price_lists.get(actor(&context), &id).await?)
}

pub async fn create_price_list(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<CreatePriceListRequest>,
) -> Result<Json<ApiResponse<PriceListDto>>, ApiErrorResponse> {
    ok(state.price_lists.create(actor(&context), request).await?)
}

pub async fn update_price_list(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<UpdatePriceListRequest>,
) -> Result<Json<ApiResponse<PriceListDto>>, ApiErrorResponse> {
    ok(state
        .price_lists
        .update(actor(&context), &id, request)
        .await?)
}

pub async fn delete_price_list(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
) -> Result<Json<ApiResponse<()>>, ApiErrorResponse> {
    state.price_lists.delete(actor(&context), &id).await?;
    ok(())
}

pub async fn list_price_list_items(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<Vec<PriceListItemDto>>>, ApiErrorResponse> {
    ok(state.price_lists.list_items(actor(&context), &id).await?)
}

pub async fn add_price_list_item(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<AddPriceListItemRequest>,
) -> Result<Json<ApiResponse<PriceListItemDto>>, ApiErrorResponse> {
    ok(state
        .price_lists
        .add_item(actor(&context), &id, request)
        .await?)
}

pub async fn delete_price_list_item(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path((id, item_id)): Path<(String, String)>,
    IdempotencyKey(_): IdempotencyKey,
) -> Result<Json<ApiResponse<()>>, ApiErrorResponse> {
    state
        .price_lists
        .delete_item(actor(&context), &id, &item_id)
        .await?;
    ok(())
}

pub async fn resolve_price(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Json(request): Json<ResolvePriceRequest>,
) -> Result<Json<ApiResponse<ResolvePriceResponse>>, ApiErrorResponse> {
    ok(state.price_lists.resolve(actor(&context), request).await?)
}
