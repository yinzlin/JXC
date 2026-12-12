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
pub struct SkuQuery {
    pub goods_id: Option<String>,
}

pub async fn create_goods(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_key): IdempotencyKey,
    Json(request): Json<CreateGoodsRequest>,
) -> Result<Json<ApiResponse<GoodsDto>>, ApiErrorResponse> {
    ok(state.goods.create_goods(context.actor, request).await?)
}

pub async fn list_goods(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<Vec<GoodsDto>>>, ApiErrorResponse> {
    ok(state.goods.list_goods(context.actor).await?)
}

pub async fn get_goods(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<GoodsDto>>, ApiErrorResponse> {
    let id = parse_uuid(&id, "物料 ID")?.into();
    ok(state.goods.get_goods(context.actor, id).await?)
}

pub async fn create_sku(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_key): IdempotencyKey,
    Json(request): Json<CreateSkuRequest>,
) -> Result<Json<ApiResponse<SkuDto>>, ApiErrorResponse> {
    ok(state.goods.create_sku(context.actor, request).await?)
}

pub async fn list_skus(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<SkuQuery>,
) -> Result<Json<ApiResponse<Vec<SkuDto>>>, ApiErrorResponse> {
    let goods_id = query
        .goods_id
        .as_deref()
        .map(|value| parse_uuid(value, "物料 ID"))
        .transpose()?
        .map(Into::into);
    ok(state.goods.list_skus(context.actor, goods_id).await?)
}

pub async fn create_unit(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_key): IdempotencyKey,
    Json(request): Json<CreateUnitRequest>,
) -> Result<Json<ApiResponse<UnitDto>>, ApiErrorResponse> {
    ok(state.goods.create_unit(context.actor, request).await?)
}

pub async fn list_units(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<Vec<UnitDto>>>, ApiErrorResponse> {
    ok(state.goods.list_units(context.actor).await?)
}

pub async fn bind_product_sku(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_key): IdempotencyKey,
    Json(request): Json<BindProductSkuRequest>,
) -> Result<Json<ApiResponse<ProductSkuBindingDto>>, ApiErrorResponse> {
    ok(state.goods.bind_product_sku(context.actor, request).await?)
}

pub async fn ensure_default_product_sku(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_key): IdempotencyKey,
    Json(request): Json<EnsureDefaultProductSkuRequest>,
) -> Result<Json<ApiResponse<ProductSkuBindingDto>>, ApiErrorResponse> {
    ok(state
        .goods
        .ensure_default_product_sku(context.actor, request)
        .await?)
}

pub async fn list_product_sku_bindings(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<Vec<ProductSkuBindingDto>>>, ApiErrorResponse> {
    ok(state.goods.list_product_sku_bindings(context.actor).await?)
}

fn parse_uuid(value: &str, label: &str) -> Result<uuid::Uuid, ApiErrorResponse> {
    value.parse().map_err(|_| {
        ApiErrorResponse::from(jxc_application::AppError::validation(format!(
            "{label}无效"
        )))
    })
}
