use axum::{
    Json,
    extract::{Extension, Path, State},
};
use jxc_application::ActorContext;
use jxc_contracts::*;
use jxc_domain::{ProductId, ProductScaleCodeId, ScaleDeviceId, SkuId};
use uuid::Uuid;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok},
    state::AppState,
};

fn actor(context: &AuthContext) -> ActorContext {
    context.actor
}

pub async fn list_scale_devices(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<Vec<ScaleDeviceDto>>>, ApiErrorResponse> {
    ok(state
        .scale
        .list_devices(actor(&context))
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn create_scale_device(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreateScaleDeviceRequest>,
) -> Result<Json<ApiResponse<ScaleDeviceDto>>, ApiErrorResponse> {
    ok(state
        .scale
        .create_device(actor(&context), request, idempotency_key.as_str())
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn update_scale_device(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdateScaleDeviceRequest>,
) -> Result<Json<ApiResponse<ScaleDeviceDto>>, ApiErrorResponse> {
    ok(state
        .scale
        .update_device(
            actor(&context),
            ScaleDeviceId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn delete_scale_device(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<serde_json::Value>>, ApiErrorResponse> {
    state
        .scale
        .delete_device(
            actor(&context),
            ScaleDeviceId::from(id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?;
    ok(serde_json::json!({ "deleted": true }))
}

pub async fn list_product_scale_codes(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiResponse<Vec<ProductScaleCodeDto>>>, ApiErrorResponse> {
    ok(state
        .scale
        .list_product_scale_codes(actor(&context), ProductId::from(id))
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn create_product_scale_code(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreateProductScaleCodeRequest>,
) -> Result<Json<ApiResponse<ProductScaleCodeDto>>, ApiErrorResponse> {
    ok(state
        .scale
        .create_product_scale_code(
            actor(&context),
            ProductId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn update_product_scale_code(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path((id, code_id)): Path<(Uuid, Uuid)>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdateProductScaleCodeRequest>,
) -> Result<Json<ApiResponse<ProductScaleCodeDto>>, ApiErrorResponse> {
    ok(state
        .scale
        .update_product_scale_code(
            actor(&context),
            ProductId::from(id),
            ProductScaleCodeId::from(code_id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn delete_product_scale_code(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path((id, code_id)): Path<(Uuid, Uuid)>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<serde_json::Value>>, ApiErrorResponse> {
    state
        .scale
        .delete_product_scale_code(
            actor(&context),
            ProductId::from(id),
            ProductScaleCodeId::from(code_id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?;
    ok(serde_json::json!({ "deleted": true }))
}

pub async fn list_sku_scale_codes(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiResponse<Vec<ProductScaleCodeDto>>>, ApiErrorResponse> {
    ok(state
        .scale
        .list_sku_scale_codes(actor(&context), SkuId::from(id))
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn create_sku_scale_code(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreateProductScaleCodeRequest>,
) -> Result<Json<ApiResponse<ProductScaleCodeDto>>, ApiErrorResponse> {
    ok(state
        .scale
        .create_sku_scale_code(
            actor(&context),
            SkuId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn update_sku_scale_code(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path((id, code_id)): Path<(Uuid, Uuid)>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdateProductScaleCodeRequest>,
) -> Result<Json<ApiResponse<ProductScaleCodeDto>>, ApiErrorResponse> {
    ok(state
        .scale
        .update_sku_scale_code(
            actor(&context),
            SkuId::from(id),
            ProductScaleCodeId::from(code_id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn delete_sku_scale_code(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path((id, code_id)): Path<(Uuid, Uuid)>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<serde_json::Value>>, ApiErrorResponse> {
    state
        .scale
        .delete_sku_scale_code(
            actor(&context),
            SkuId::from(id),
            ProductScaleCodeId::from(code_id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?;
    ok(serde_json::json!({ "deleted": true }))
}

pub async fn parse_scale_barcode(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Json(request): Json<ScaleBarcodeParseRequest>,
) -> Result<Json<ApiResponse<ScaleBarcodeParseResultDto>>, ApiErrorResponse> {
    ok(state
        .scale
        .parse_barcode(actor(&context), request)
        .await
        .map_err(ApiErrorResponse::from)?)
}
