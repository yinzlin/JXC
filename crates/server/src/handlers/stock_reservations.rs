use axum::{
    Json,
    extract::{Extension, Path, Query, State},
};
use jxc_application::{ChangeReservation, ReserveStock};
use jxc_contracts::*;
use jxc_domain::{SkuId, StockReservationId, WarehouseId};
use serde::Deserialize;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct ReservationQuery {
    pub warehouse_id: Option<String>,
    pub sku_id: Option<String>,
    #[serde(default)]
    pub active_only: bool,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub async fn create_stock_reservation(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<CreateStockReservationRequest>,
) -> Result<Json<ApiResponse<StockReservationDto>>, ApiErrorResponse> {
    let command = ReserveStock {
        tenant_id: context.actor.tenant_id,
        warehouse_id: request.warehouse_id.into(),
        sku_id: request.sku_id.into(),
        batch_no: request.batch_no.unwrap_or_default(),
        quantity: request
            .quantity
            .parse()
            .map_err(jxc_application::AppError::from)?,
        source_type: request.source_type,
        source_id: request.source_id,
        request_key: key,
        occurred_at: chrono::Utc::now(),
    };
    ok(state
        .stock_reservations
        .reserve(context.actor, command)
        .await?)
}

pub async fn list_stock_reservations(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ReservationQuery>,
) -> Result<Json<ApiResponse<Vec<StockReservationDto>>>, ApiErrorResponse> {
    let warehouse_id = query
        .warehouse_id
        .as_deref()
        .map(parse_uuid)
        .transpose()?
        .map(WarehouseId::from);
    let sku_id = query
        .sku_id
        .as_deref()
        .map(parse_uuid)
        .transpose()?
        .map(SkuId::from);
    ok(state
        .stock_reservations
        .list(
            context.actor,
            warehouse_id,
            sku_id,
            query.active_only,
            query.limit.unwrap_or(50),
            query.offset.unwrap_or(0),
        )
        .await?)
}

pub async fn get_stock_reservation(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<StockReservationDto>>, ApiErrorResponse> {
    let id = parse_uuid(&id)?.into();
    ok(state.stock_reservations.get(context.actor, id).await?)
}

pub async fn list_stock_reservation_events(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<Vec<StockReservationEventDto>>>, ApiErrorResponse> {
    let id: StockReservationId = parse_uuid(&id)?.into();
    ok(state.stock_reservations.events(context.actor, id).await?)
}

pub async fn release_stock_reservation(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<ChangeStockReservationRequest>,
) -> Result<Json<ApiResponse<StockReservationDto>>, ApiErrorResponse> {
    let command = change_command(context.actor.tenant_id, id, request, key)?;
    ok(state
        .stock_reservations
        .release(context.actor, command)
        .await?)
}

pub async fn consume_stock_reservation(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<ChangeStockReservationRequest>,
) -> Result<Json<ApiResponse<StockReservationDto>>, ApiErrorResponse> {
    let command = change_command(context.actor.tenant_id, id, request, key)?;
    ok(state
        .stock_reservations
        .consume(context.actor, command)
        .await?)
}

fn change_command(
    tenant_id: jxc_domain::TenantId,
    id: String,
    request: ChangeStockReservationRequest,
    key: String,
) -> Result<ChangeReservation, ApiErrorResponse> {
    Ok(ChangeReservation {
        tenant_id,
        reservation_id: parse_uuid(&id)?.into(),
        quantity: request
            .quantity
            .map(|value| value.parse())
            .transpose()
            .map_err(jxc_application::AppError::from)?,
        request_key: key,
        occurred_at: chrono::Utc::now(),
    })
}

fn parse_uuid(value: &str) -> Result<uuid::Uuid, ApiErrorResponse> {
    value.parse().map_err(|_| {
        ApiErrorResponse::from(jxc_application::AppError::validation("预占记录 ID 无效"))
    })
}
