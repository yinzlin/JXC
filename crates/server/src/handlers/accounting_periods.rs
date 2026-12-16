use axum::{
    Json,
    extract::{Extension, Path, Query, State},
};
use jxc_contracts::{
    AccountingPeriodDto, AccountingPeriodListQuery, AccountingPeriodListResponse, ApiResponse,
    ChangeAccountingPeriodRequest,
};

use crate::{auth::AuthContext, error::ApiErrorResponse, handlers::ok, state::AppState};

pub async fn list_accounting_periods(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<AccountingPeriodListQuery>,
) -> Result<Json<ApiResponse<AccountingPeriodListResponse>>, ApiErrorResponse> {
    ok(state.accounting_periods.list(context.actor, query).await?)
}

pub async fn get_accounting_period(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(period): Path<String>,
) -> Result<Json<ApiResponse<AccountingPeriodDto>>, ApiErrorResponse> {
    ok(state.accounting_periods.get(context.actor, period).await?)
}

pub async fn close_accounting_period(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(period): Path<String>,
    Json(request): Json<ChangeAccountingPeriodRequest>,
) -> Result<Json<ApiResponse<AccountingPeriodDto>>, ApiErrorResponse> {
    ok(state
        .accounting_periods
        .close(context.actor, period, request)
        .await?)
}

pub async fn reopen_accounting_period(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(period): Path<String>,
    Json(request): Json<ChangeAccountingPeriodRequest>,
) -> Result<Json<ApiResponse<AccountingPeriodDto>>, ApiErrorResponse> {
    ok(state
        .accounting_periods
        .reopen(context.actor, period, request)
        .await?)
}
