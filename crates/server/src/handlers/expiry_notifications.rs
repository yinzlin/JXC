use axum::{
    Json,
    extract::{Extension, Path, Query, State},
};
use jxc_application::ActorContext;
use jxc_contracts::{
    ApiResponse, ExpiryAlertDto, ExpiryAlertSummaryDto, ExpiryScanResultDto,
    ExpiryWebhookConfigDto, HandleExpiryAlertRequest, SaveExpiryWebhookConfigRequest,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct ExpiryAlertQuery {
    pub status: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

fn actor(context: &AuthContext) -> ActorContext {
    context.actor
}

pub async fn list_expiry_alerts(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ExpiryAlertQuery>,
) -> Result<Json<ApiResponse<jxc_contracts::Page<ExpiryAlertDto>>>, ApiErrorResponse> {
    let limit = query.limit.unwrap_or(50);
    let offset = query.offset.unwrap_or(0);
    let page = state
        .expiry_notifications
        .list(actor(&context), query.status, limit, offset)
        .await?;
    ok(page)
}

pub async fn expiry_alert_summary(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<ExpiryAlertSummaryDto>>, ApiErrorResponse> {
    ok(state.expiry_notifications.summary(actor(&context)).await?)
}

pub async fn mark_expiry_alert_read(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiResponse<()>>, ApiErrorResponse> {
    state
        .expiry_notifications
        .mark_read(actor(&context), id)
        .await?;
    ok(())
}

pub async fn mark_all_expiry_alerts_read(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<u64>>, ApiErrorResponse> {
    ok(state
        .expiry_notifications
        .mark_all_read(actor(&context))
        .await?)
}

pub async fn handle_expiry_alert(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<HandleExpiryAlertRequest>,
) -> Result<Json<ApiResponse<ExpiryAlertDto>>, ApiErrorResponse> {
    ok(state
        .expiry_notifications
        .handle(actor(&context), id, request.remark, &key)
        .await?)
}

pub async fn get_expiry_webhook_config(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<ExpiryWebhookConfigDto>>, ApiErrorResponse> {
    ok(state
        .expiry_notifications
        .webhook_config(actor(&context))
        .await?)
}

pub async fn save_expiry_webhook_config(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<SaveExpiryWebhookConfigRequest>,
) -> Result<Json<ApiResponse<ExpiryWebhookConfigDto>>, ApiErrorResponse> {
    ok(state
        .expiry_notifications
        .save_webhook_config(actor(&context), request, &key)
        .await?)
}

pub async fn scan_expiry_alerts(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<ExpiryScanResultDto>>, ApiErrorResponse> {
    let events = state.expiry_notifications.scan(context.actor).await?;
    ok(ExpiryScanResultDto { events })
}
