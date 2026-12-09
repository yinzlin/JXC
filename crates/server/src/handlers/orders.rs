use axum::{
    Json,
    extract::{Extension, Path, Query, State},
};
use jxc_application::ActorContext;
use jxc_contracts::*;
use jxc_domain::{PurchaseOrderId, SalesOrderId};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok, ok_page},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct OrderListQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

fn actor(context: &AuthContext) -> ActorContext {
    context.actor
}

pub async fn list_purchase_orders(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<OrderListQuery>,
) -> Result<Json<ApiResponse<Page<PurchaseOrderDto>>>, ApiErrorResponse> {
    ok_page(
        state
            .purchase
            .list(actor(&context), query.limit, query.offset)
            .await
            .map_err(ApiErrorResponse::from)?,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
}

pub async fn create_purchase_order(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreatePurchaseOrderRequest>,
) -> Result<Json<ApiResponse<PurchaseOrderDto>>, ApiErrorResponse> {
    ok(state
        .purchase
        .create(actor(&context), request, idempotency_key.as_str())
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn get_purchase_order(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiResponse<PurchaseOrderDto>>, ApiErrorResponse> {
    ok(state
        .purchase
        .get(actor(&context), PurchaseOrderId::from(id))
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn submit_purchase_order(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<PurchaseOrderDto>>, ApiErrorResponse> {
    ok(state
        .purchase
        .submit(
            actor(&context),
            PurchaseOrderId::from(id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn cancel_purchase_order(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<PurchaseOrderDto>>, ApiErrorResponse> {
    ok(state
        .purchase
        .cancel(
            actor(&context),
            PurchaseOrderId::from(id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn receive_purchase_order(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<ReceivePurchaseRequest>,
) -> Result<Json<ApiResponse<PurchaseOrderDto>>, ApiErrorResponse> {
    ok(state
        .purchase
        .receive(
            actor(&context),
            PurchaseOrderId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn close_purchase_short(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<ClosePurchaseShortRequest>,
) -> Result<Json<ApiResponse<PurchaseOrderDto>>, ApiErrorResponse> {
    ok(state
        .purchase
        .close_short(
            actor(&context),
            PurchaseOrderId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn list_sales_orders(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<OrderListQuery>,
) -> Result<Json<ApiResponse<Page<SalesOrderDto>>>, ApiErrorResponse> {
    ok_page(
        state
            .sales
            .list(actor(&context), query.limit, query.offset)
            .await
            .map_err(ApiErrorResponse::from)?,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
}

pub async fn create_sales_order(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<CreateSalesOrderRequest>,
) -> Result<Json<ApiResponse<SalesOrderDto>>, ApiErrorResponse> {
    ok(state
        .sales
        .create(actor(&context), request, idempotency_key.as_str())
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn get_sales_order(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiResponse<SalesOrderDto>>, ApiErrorResponse> {
    ok(state
        .sales
        .get(actor(&context), SalesOrderId::from(id))
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn submit_sales_order(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<SalesOrderDto>>, ApiErrorResponse> {
    ok(state
        .sales
        .submit(
            actor(&context),
            SalesOrderId::from(id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn cancel_sales_order(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
) -> Result<Json<ApiResponse<SalesOrderDto>>, ApiErrorResponse> {
    ok(state
        .sales
        .cancel(
            actor(&context),
            SalesOrderId::from(id),
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}

pub async fn ship_sales_order(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(idempotency_key): IdempotencyKey,
    Json(request): Json<ShipSalesRequest>,
) -> Result<Json<ApiResponse<SalesOrderDto>>, ApiErrorResponse> {
    ok(state
        .sales
        .ship(
            actor(&context),
            SalesOrderId::from(id),
            request,
            idempotency_key.as_str(),
        )
        .await
        .map_err(ApiErrorResponse::from)?)
}
