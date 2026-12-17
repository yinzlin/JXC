use axum::{
    Json,
    extract::{Extension, Path, Query, State},
};
use jxc_application::ActorContext;
use jxc_contracts::{
    ApiResponse, CostingMethodChangeDto, DecideCostingMethodChange, Page,
    RequestCostingMethodChange,
};
use jxc_domain::{CostingMethodChangeId, CostingMethodChangeStatus, SkuId};
use serde::Deserialize;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok},
    state::AppState,
};

fn actor(context: &AuthContext) -> ActorContext {
    context.actor
}

#[derive(Debug, Deserialize)]
pub struct ChangeListQuery {
    pub status: Option<String>,
    pub sku_id: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub async fn list_changes(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ChangeListQuery>,
) -> Result<Json<ApiResponse<Page<CostingMethodChangeDto>>>, ApiErrorResponse> {
    let status = match query.status.as_deref() {
        Some(raw) => Some(CostingMethodChangeStatus::parse(raw).ok_or_else(|| {
            ApiErrorResponse::from(jxc_application::AppError::validation("审批状态无效"))
        })?),
        None => None,
    };
    let sku_id = match query.sku_id.as_deref() {
        Some(raw) if !raw.trim().is_empty() => Some(raw.trim().parse::<SkuId>().map_err(|_| {
            ApiErrorResponse::from(jxc_application::AppError::validation("SKU ID 无效"))
        })?),
        _ => None,
    };
    let limit = query.limit.unwrap_or(50);
    let offset = query.offset.unwrap_or(0);
    let page = state
        .costing_method_changes
        .list(actor(&context), sku_id, status, limit, offset)
        .await?;
    ok(Page::new(page.items, page.total, limit, offset))
}

pub async fn get_change(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<CostingMethodChangeDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state
        .costing_method_changes
        .get(actor(&context), id)
        .await?)
}

pub async fn request_change(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<RequestCostingMethodChange>,
) -> Result<Json<ApiResponse<CostingMethodChangeDto>>, ApiErrorResponse> {
    ok(state
        .costing_method_changes
        .request(actor(&context), request)
        .await?)
}

pub async fn decide_change(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<DecideCostingMethodChange>,
) -> Result<Json<ApiResponse<CostingMethodChangeDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state
        .costing_method_changes
        .decide(actor(&context), id, request)
        .await?)
}

fn parse_id(value: &str) -> Result<CostingMethodChangeId, ApiErrorResponse> {
    value
        .parse::<uuid::Uuid>()
        .map(CostingMethodChangeId::from)
        .map_err(|_| ApiErrorResponse::from(jxc_application::AppError::validation("ID 无效")))
}
