use axum::{
    Json,
    extract::{Extension, Query, State},
};
use jxc_contracts::{ApiResponse, MasterDataAuditLogDto, MasterDataAuditQuery, Page};

use crate::{auth::AuthContext, error::ApiErrorResponse, handlers::ok, state::AppState};

pub async fn list_master_data_audit_logs(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<MasterDataAuditQuery>,
) -> Result<Json<ApiResponse<Page<MasterDataAuditLogDto>>>, ApiErrorResponse> {
    let page = state.master_data_audit.list(context.actor, query).await?;
    ok(page)
}
