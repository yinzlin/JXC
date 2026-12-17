use axum::{
    Json,
    extract::{Extension, Path, Query, State},
};
use jxc_application::ActorContext;
use jxc_contracts::{
    ApiResponse, ChangeMonthEndClosingRequest, CreateMonthEndClosingRequest, MonthEndClosingDto,
    MonthEndClosingListQuery,
};
use jxc_domain::{MonthEndClosingId, SkuId, WarehouseId};

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok, ok_page},
    state::AppState,
};

fn actor(context: &AuthContext) -> ActorContext {
    context.actor
}

fn parse_id(value: &str) -> Result<MonthEndClosingId, ApiErrorResponse> {
    value
        .parse::<uuid::Uuid>()
        .map(MonthEndClosingId::from)
        .map_err(|_| jxc_application::AppError::validation("月结单 ID 无效").into())
}

fn parse_warehouse(value: Option<&str>) -> Result<Option<WarehouseId>, ApiErrorResponse> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        Some(raw) => raw
            .parse::<uuid::Uuid>()
            .map(|id| Some(WarehouseId::from(id)))
            .map_err(|_| jxc_application::AppError::validation("仓库 ID 无效").into()),
        None => Ok(None),
    }
}

fn parse_sku(value: Option<&str>) -> Result<Option<SkuId>, ApiErrorResponse> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        Some(raw) => raw
            .parse::<uuid::Uuid>()
            .map(|id| Some(SkuId::from(id)))
            .map_err(|_| jxc_application::AppError::validation("SKU ID 无效").into()),
        None => Ok(None),
    }
}

pub async fn list_closings(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<MonthEndClosingListQuery>,
) -> Result<Json<ApiResponse<jxc_contracts::Page<MonthEndClosingDto>>>, ApiErrorResponse> {
    let warehouse_id = parse_warehouse(query.warehouse_id.as_deref())?;
    let sku_id = parse_sku(query.sku_id.as_deref())?;
    let limit = query.limit.unwrap_or(50);
    let offset = query.offset.unwrap_or(0);
    let page = state
        .month_end_closings
        .list(
            actor(&context),
            query.period.as_deref(),
            warehouse_id,
            sku_id,
            limit,
            offset,
        )
        .await?;
    ok_page(page, limit, offset)
}

pub async fn get_closing(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<MonthEndClosingDto>>, ApiErrorResponse> {
    ok(state
        .month_end_closings
        .get(actor(&context), parse_id(&id)?)
        .await?)
}

pub async fn calculate_closing(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<CreateMonthEndClosingRequest>,
) -> Result<Json<ApiResponse<MonthEndClosingDto>>, ApiErrorResponse> {
    ok(state
        .month_end_closings
        .calculate(actor(&context), request)
        .await?)
}

pub async fn review_closing(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<ChangeMonthEndClosingRequest>,
) -> Result<Json<ApiResponse<MonthEndClosingDto>>, ApiErrorResponse> {
    ok(state
        .month_end_closings
        .review(actor(&context), parse_id(&id)?, request)
        .await?)
}

pub async fn lock_closing(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<ChangeMonthEndClosingRequest>,
) -> Result<Json<ApiResponse<MonthEndClosingDto>>, ApiErrorResponse> {
    ok(state
        .month_end_closings
        .lock(actor(&context), parse_id(&id)?, request)
        .await?)
}

pub async fn reopen_closing(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<ChangeMonthEndClosingRequest>,
) -> Result<Json<ApiResponse<MonthEndClosingDto>>, ApiErrorResponse> {
    ok(state
        .month_end_closings
        .reopen(actor(&context), parse_id(&id)?, request)
        .await?)
}
