use axum::{
    Json,
    extract::{Extension, Path, Query, State},
};
use jxc_contracts::*;
use jxc_domain::ExternalMappingId;
use serde::Deserialize;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct ExternalMappingListQuery {
    pub entity_type: Option<String>,
    pub source_system: Option<String>,
    pub target_id: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct ExternalMappingSourceQuery {
    pub entity_type: String,
    pub source_system: String,
    pub source_code: String,
}

pub async fn list_external_mappings(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ExternalMappingListQuery>,
) -> Result<Json<ApiResponse<Page<ExternalMappingDto>>>, ApiErrorResponse> {
    let target_id = query
        .target_id
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .map(|value| parse_uuid(value, "目标 ID"))
        .transpose()?;
    ok(state
        .external_mappings
        .list(
            context.actor,
            query.entity_type,
            query.source_system,
            target_id,
            query.limit.unwrap_or(50),
            query.offset.unwrap_or(0),
        )
        .await?)
}

pub async fn find_external_mapping_by_source(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ExternalMappingSourceQuery>,
) -> Result<Json<ApiResponse<ExternalMappingDto>>, ApiErrorResponse> {
    ok(state
        .external_mappings
        .find_by_source(
            context.actor,
            query.entity_type,
            query.source_system,
            query.source_code,
        )
        .await?)
}

pub async fn get_external_mapping(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<ExternalMappingDto>>, ApiErrorResponse> {
    let id: ExternalMappingId = parse_uuid(&id, "映射 ID")?.into();
    ok(state.external_mappings.get(context.actor, id).await?)
}

pub async fn bind_external_mapping(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<BindExternalMappingRequest>,
) -> Result<Json<ApiResponse<ExternalMappingDto>>, ApiErrorResponse> {
    ok(state
        .external_mappings
        .bind(context.actor, request, &key)
        .await?)
}

pub async fn unbind_external_mapping(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
) -> Result<Json<ApiResponse<UnbindExternalMappingResponse>>, ApiErrorResponse> {
    let id: ExternalMappingId = parse_uuid(&id, "映射 ID")?.into();
    state
        .external_mappings
        .unbind(context.actor, id, &key)
        .await?;
    ok(UnbindExternalMappingResponse {
        id: id.as_uuid(),
        unbound: true,
    })
}

fn parse_uuid(value: &str, label: &str) -> Result<uuid::Uuid, ApiErrorResponse> {
    value.parse().map_err(|_| {
        ApiErrorResponse::from(jxc_application::AppError::validation(format!(
            "{label}无效"
        )))
    })
}
