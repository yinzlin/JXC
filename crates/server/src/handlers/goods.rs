use axum::{
    Json,
    extract::{Extension, Path, Query, State},
};
use jxc_contracts::*;
use jxc_domain::DeactivationTarget;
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

#[derive(Debug, Deserialize)]
pub struct GoodsSearchQuery {
    pub keyword: Option<String>,
    pub active: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct GoodsMergeImpactQuery {
    pub target_id: String,
}

pub async fn create_goods(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<CreateGoodsRequest>,
) -> Result<Json<ApiResponse<GoodsDto>>, ApiErrorResponse> {
    ok(state
        .goods
        .create_goods(context.actor, request, &key)
        .await?)
}

pub async fn create_goods_with_default_sku(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<CreateGoodsWithDefaultSkuRequest>,
) -> Result<Json<ApiResponse<GoodsWithDefaultSkuDto>>, ApiErrorResponse> {
    ok(state
        .goods
        .create_goods_with_default_sku(context.actor, request, &key)
        .await?)
}

pub async fn search_goods(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<GoodsSearchQuery>,
) -> Result<Json<ApiResponse<Page<GoodsDto>>>, ApiErrorResponse> {
    let limit = query.limit.unwrap_or(50);
    let offset = query.offset.unwrap_or(0);
    ok(state
        .goods
        .search_goods(context.actor, query.keyword, query.active, limit, offset)
        .await?)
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

pub async fn update_goods(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<UpdateGoodsRequest>,
) -> Result<Json<ApiResponse<GoodsDto>>, ApiErrorResponse> {
    let id = parse_uuid(&id, "物料 ID")?.into();
    ok(state
        .goods
        .update_goods(context.actor, id, request, &key)
        .await?)
}

pub async fn goods_deactivation_impact(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<DeactivationImpactDto>>, ApiErrorResponse> {
    let id = parse_uuid(&id, "物料 ID")?.into();
    ok(state
        .goods
        .deactivation_impact(context.actor, DeactivationTarget::Goods(id))
        .await?)
}

pub async fn goods_merge_impact(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    Query(query): Query<GoodsMergeImpactQuery>,
) -> Result<Json<ApiResponse<GoodsMergeImpactDto>>, ApiErrorResponse> {
    let source = parse_uuid(&id, "源物料 ID")?.into();
    let target = parse_uuid(&query.target_id, "目标物料 ID")?.into();
    ok(state
        .goods
        .goods_merge_impact(context.actor, source, target)
        .await?)
}

pub async fn merge_goods(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<GoodsMergeRequest>,
) -> Result<Json<ApiResponse<GoodsMergeResultDto>>, ApiErrorResponse> {
    let source = parse_uuid(&id, "源物料 ID")?.into();
    ok(state
        .goods
        .merge_goods(context.actor, source, request, &key)
        .await?)
}

pub async fn scan_sku(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Json(request): Json<SkuScanRequest>,
) -> Result<Json<ApiResponse<SkuScanResultDto>>, ApiErrorResponse> {
    ok(state.goods.scan_sku(context.actor, request).await?)
}

pub async fn sku_legacy_product(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<SkuLegacyProductDto>>, ApiErrorResponse> {
    let id = parse_uuid(&id, "SKU ID")?.into();
    ok(state.goods.sku_legacy_product(context.actor, id).await?)
}

pub async fn ensure_legacy_product_for_sku(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
) -> Result<Json<ApiResponse<SkuLegacyProductDto>>, ApiErrorResponse> {
    let id = parse_uuid(&id, "SKU ID")?.into();
    ok(state
        .goods
        .ensure_legacy_product_for_sku(context.actor, id, &key)
        .await?)
}

pub async fn create_sku(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<CreateSkuRequest>,
) -> Result<Json<ApiResponse<SkuDto>>, ApiErrorResponse> {
    ok(state.goods.create_sku(context.actor, request, &key).await?)
}

pub async fn get_sku(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<SkuDto>>, ApiErrorResponse> {
    let id = parse_uuid(&id, "SKU ID")?.into();
    ok(state.goods.get_sku(context.actor, id).await?)
}

pub async fn update_sku(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<UpdateSkuRequest>,
) -> Result<Json<ApiResponse<SkuDto>>, ApiErrorResponse> {
    let id = parse_uuid(&id, "SKU ID")?.into();
    ok(state
        .goods
        .update_sku(context.actor, id, request, &key)
        .await?)
}

pub async fn sku_deactivation_impact(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<DeactivationImpactDto>>, ApiErrorResponse> {
    let id = parse_uuid(&id, "SKU ID")?.into();
    ok(state
        .goods
        .deactivation_impact(context.actor, DeactivationTarget::Sku(id))
        .await?)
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
