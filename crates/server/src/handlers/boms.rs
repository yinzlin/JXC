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
pub struct BomQuery {
    pub goods_id: Option<String>,
    pub enabled: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

fn actor(context: &AuthContext) -> jxc_application::ActorContext {
    context.actor
}

pub async fn list_boms(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<BomQuery>,
) -> Result<Json<ApiResponse<Page<BomDto>>>, ApiErrorResponse> {
    ok(state
        .boms
        .list(
            actor(&context),
            query.goods_id.as_deref(),
            query.enabled,
            query.limit,
            query.offset,
        )
        .await?)
}

pub async fn get_bom(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<BomDto>>, ApiErrorResponse> {
    ok(state.boms.get(actor(&context), &id).await?)
}

pub async fn create_bom(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<CreateBomRequest>,
) -> Result<Json<ApiResponse<BomDto>>, ApiErrorResponse> {
    ok(state.boms.create(actor(&context), request).await?)
}

pub async fn update_bom(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<UpdateBomRequest>,
) -> Result<Json<ApiResponse<BomDto>>, ApiErrorResponse> {
    ok(state.boms.update(actor(&context), &id, request).await?)
}

pub async fn delete_bom(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
) -> Result<Json<ApiResponse<()>>, ApiErrorResponse> {
    state.boms.delete(actor(&context), &id).await?;
    ok(())
}

pub async fn list_bom_items(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<Vec<BomItemDto>>>, ApiErrorResponse> {
    ok(state.boms.list_items(actor(&context), &id).await?)
}

pub async fn add_bom_item(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<AddBomItemRequest>,
) -> Result<Json<ApiResponse<BomItemDto>>, ApiErrorResponse> {
    ok(state.boms.add_item(actor(&context), &id, request).await?)
}

pub async fn delete_bom_item(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path((id, item_id)): Path<(String, String)>,
    IdempotencyKey(_): IdempotencyKey,
) -> Result<Json<ApiResponse<()>>, ApiErrorResponse> {
    state
        .boms
        .delete_item(actor(&context), &id, &item_id)
        .await?;
    ok(())
}
