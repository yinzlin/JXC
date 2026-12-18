use axum::{
    Json,
    extract::{Extension, Path, Query, State},
};
use jxc_application::ActorContext;
use jxc_contracts::{
    ApiResponse, ReconciliationAlertDto, ReconciliationAlertQuery, ReconciliationRunDto,
    ReconciliationRunQuery, ResolveReconciliationAlertRequest,
};
use jxc_domain::ReconciliationAlertId;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok},
    state::AppState,
};

fn actor(context: &AuthContext) -> ActorContext {
    context.actor
}

/// 管理员触发当前租户的全仓对账巡检并落库。
pub async fn run_inspection(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_): IdempotencyKey,
) -> Result<Json<ApiResponse<ReconciliationRunDto>>, ApiErrorResponse> {
    ok(state
        .reconciliation_inspection
        .run_current_tenant(actor(&context))
        .await?)
}

pub async fn list_runs(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ReconciliationRunQuery>,
) -> Result<Json<ApiResponse<jxc_contracts::Page<ReconciliationRunDto>>>, ApiErrorResponse> {
    ok(state
        .reconciliation_inspection
        .list_runs(actor(&context), query)
        .await?)
}

pub async fn list_alerts(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ReconciliationAlertQuery>,
) -> Result<Json<ApiResponse<jxc_contracts::Page<ReconciliationAlertDto>>>, ApiErrorResponse> {
    ok(state
        .reconciliation_inspection
        .list_alerts(actor(&context), query)
        .await?)
}

pub async fn resolve_alert(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<ResolveReconciliationAlertRequest>,
) -> Result<Json<ApiResponse<ReconciliationAlertDto>>, ApiErrorResponse> {
    let alert_id = id
        .parse::<uuid::Uuid>()
        .map(ReconciliationAlertId::from)
        .map_err(|_| jxc_application::AppError::validation("告警 ID 无效"))?;
    ok(state
        .reconciliation_inspection
        .resolve_alert(actor(&context), alert_id, &request.reason)
        .await?)
}
