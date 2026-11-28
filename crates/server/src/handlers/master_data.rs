use axum::{
    Json,
    extract::{Extension, Path, Query, State},
};
use jxc_application::ActorContext;
use jxc_contracts::*;
use jxc_domain::{PartnerId, ProductId, WarehouseId};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok, ok_page},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub keyword: Option<String>,
    pub kind: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

fn actor(context: &AuthContext) -> ActorContext {
    context.actor
}

pub async fn list_products(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ListQuery>,
) -> Result<Json<ApiResponse<Page<ProductDto>>>, ApiErrorResponse> {
    ok_page(
        state
            .master_data
            .list_products(actor(&context), query.keyword, query.limit, query.offset)
            .await
            .map_err(ApiErrorResponse::from)?,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
}

pub async fn create_product(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreateProductRequest>,
) -> Result<Json<ApiResponse<ProductDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .create_product(actor(&context), request, idempotency_key.as_str())
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn get_product(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiResponse<ProductDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .get_product(actor(&context), ProductId::from(id))
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn update_product(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdateProductRequest>,
) -> Result<Json<ApiResponse<ProductDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .update_product(
            actor(&context),
            ProductId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn delete_product(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<ProductDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .delete_product(
            actor(&context),
            ProductId::from(id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn list_warehouses(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ListQuery>,
) -> Result<Json<ApiResponse<Page<WarehouseDto>>>, ApiErrorResponse> {
    ok_page(
        state
            .master_data
            .list_warehouses(actor(&context), query.keyword, query.limit, query.offset)
            .await
            .map_err(ApiErrorResponse::from)?,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
}

pub async fn create_warehouse(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreateWarehouseRequest>,
) -> Result<Json<ApiResponse<WarehouseDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .create_warehouse(actor(&context), request, idempotency_key.as_str())
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn get_warehouse(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiResponse<WarehouseDto>>, ApiErrorResponse> {
    let warehouse = state
        .master_data
        .get_warehouse(actor(&context), WarehouseId::from(id))
        .await
        .map_err(ApiErrorResponse::from)?;
    ok(warehouse)
}

pub async fn update_warehouse(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdateWarehouseRequest>,
) -> Result<Json<ApiResponse<WarehouseDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .update_warehouse(
            actor(&context),
            WarehouseId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn delete_warehouse(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<WarehouseDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .delete_warehouse(
            actor(&context),
            WarehouseId::from(id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn list_partners(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ListQuery>,
) -> Result<Json<ApiResponse<Page<PartnerDto>>>, ApiErrorResponse> {
    ok_page(
        state
            .master_data
            .list_partners(
                actor(&context),
                query.kind,
                query.keyword,
                query.limit,
                query.offset,
            )
            .await
            .map_err(ApiErrorResponse::from)?,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
}

pub async fn create_partner(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreatePartnerRequest>,
) -> Result<Json<ApiResponse<PartnerDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .create_partner(actor(&context), request, idempotency_key.as_str())
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn get_partner(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiResponse<PartnerDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .get_partner(actor(&context), PartnerId::from(id))
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn delete_partner(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<PartnerDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .delete_partner(
            actor(&context),
            PartnerId::from(id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn update_partner(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<UpdatePartnerRequest>,
) -> Result<Json<ApiResponse<PartnerDto>>, ApiErrorResponse> {
    ok(state
        .master_data
        .update_partner(
            actor(&context),
            PartnerId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}
