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
pub struct AttributeDefinitionQuery {
    pub status: Option<String>,
    pub industry_code: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

fn actor(context: &AuthContext) -> jxc_application::ActorContext {
    context.actor
}

pub async fn list_attribute_definitions(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<AttributeDefinitionQuery>,
) -> Result<Json<ApiResponse<Page<AttributeDefinitionDto>>>, ApiErrorResponse> {
    ok(state
        .attributes
        .list_definitions(
            actor(&context),
            query.status.as_deref(),
            query.industry_code.as_deref(),
            query.limit,
            query.offset,
        )
        .await?)
}

pub async fn get_attribute_definition(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<AttributeDefinitionDto>>, ApiErrorResponse> {
    ok(state
        .attributes
        .get_definition(actor(&context), &id)
        .await?)
}

pub async fn create_attribute_definition(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<CreateAttributeDefinitionRequest>,
) -> Result<Json<ApiResponse<AttributeDefinitionDto>>, ApiErrorResponse> {
    ok(state
        .attributes
        .create_definition(actor(&context), request)
        .await?)
}

pub async fn update_attribute_definition(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<UpdateAttributeDefinitionRequest>,
) -> Result<Json<ApiResponse<AttributeDefinitionDto>>, ApiErrorResponse> {
    ok(state
        .attributes
        .update_definition(actor(&context), &id, request)
        .await?)
}

pub async fn set_goods_attribute_value(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<SetGoodsAttributeValueRequest>,
) -> Result<Json<ApiResponse<GoodsAttributeValueDto>>, ApiErrorResponse> {
    ok(state.attributes.set_value(actor(&context), request).await?)
}

pub async fn list_goods_attribute_values(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(goods_id): Path<String>,
) -> Result<Json<ApiResponse<Vec<GoodsAttributeValueDto>>>, ApiErrorResponse> {
    ok(state
        .attributes
        .list_values(actor(&context), &goods_id)
        .await?)
}
