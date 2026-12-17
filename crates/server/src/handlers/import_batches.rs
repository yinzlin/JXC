use axum::{
    Json,
    extract::{Extension, Path, Query, State},
};
use jxc_application::ActorContext;
use jxc_contracts::{
    ApiResponse, AppendImportRowsRequest, ConfirmImportMatchRequest, CreateImportBatchRequest,
    ImportBatchDto, ImportBatchListQuery, ImportBatchReportDto, ImportConflictDto,
    ImportStagingRowDto, RollbackImportBatchRequest,
};
use jxc_domain::{ImportBatchId, ImportRowStatus, ImportStagingId};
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

fn parse_batch_id(value: &str) -> Result<ImportBatchId, ApiErrorResponse> {
    value
        .parse::<uuid::Uuid>()
        .map(ImportBatchId::from)
        .map_err(|_| jxc_application::AppError::validation("导入批次 ID 无效").into())
}

fn parse_row_id(value: &str) -> Result<ImportStagingId, ApiErrorResponse> {
    value
        .parse::<uuid::Uuid>()
        .map(ImportStagingId::from)
        .map_err(|_| jxc_application::AppError::validation("导入行 ID 无效").into())
}

#[derive(Debug, Deserialize)]
pub struct RowListQuery {
    pub status: Option<String>,
}

pub async fn list_batches(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<ImportBatchListQuery>,
) -> Result<Json<ApiResponse<jxc_contracts::Page<ImportBatchDto>>>, ApiErrorResponse> {
    ok(state.import_batches.list(actor(&context), query).await?)
}

pub async fn get_batch(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<ImportBatchDto>>, ApiErrorResponse> {
    ok(state
        .import_batches
        .get(actor(&context), parse_batch_id(&id)?)
        .await?)
}

pub async fn create_batch(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<CreateImportBatchRequest>,
) -> Result<Json<ApiResponse<ImportBatchDto>>, ApiErrorResponse> {
    ok(state
        .import_batches
        .create(actor(&context), request)
        .await?)
}

pub async fn append_rows(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<AppendImportRowsRequest>,
) -> Result<Json<ApiResponse<ImportBatchDto>>, ApiErrorResponse> {
    ok(state
        .import_batches
        .append_rows(actor(&context), parse_batch_id(&id)?, request)
        .await?)
}

pub async fn list_rows(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    Query(query): Query<RowListQuery>,
) -> Result<Json<ApiResponse<Vec<ImportStagingRowDto>>>, ApiErrorResponse> {
    let status = match query.status.as_deref() {
        Some(raw) => Some(
            ImportRowStatus::parse(raw)
                .ok_or_else(|| jxc_application::AppError::validation("导入行状态无效"))?,
        ),
        None => None,
    };
    ok(state
        .import_batches
        .list_rows(actor(&context), parse_batch_id(&id)?, status)
        .await?)
}

pub async fn run_matching(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
) -> Result<Json<ApiResponse<ImportBatchDto>>, ApiErrorResponse> {
    ok(state
        .import_batches
        .run_matching(actor(&context), parse_batch_id(&id)?)
        .await?)
}

pub async fn list_conflicts(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<Vec<ImportConflictDto>>>, ApiErrorResponse> {
    ok(state
        .import_batches
        .conflicts(actor(&context), parse_batch_id(&id)?)
        .await?)
}

pub async fn confirm_match(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path((id, row_id)): Path<(String, String)>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<ConfirmImportMatchRequest>,
) -> Result<Json<ApiResponse<ImportStagingRowDto>>, ApiErrorResponse> {
    ok(state
        .import_batches
        .confirm(
            actor(&context),
            parse_batch_id(&id)?,
            parse_row_id(&row_id)?,
            request,
        )
        .await?)
}

pub async fn verify_batch(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
) -> Result<Json<ApiResponse<ImportBatchReportDto>>, ApiErrorResponse> {
    ok(state
        .import_batches
        .verify(actor(&context), parse_batch_id(&id)?)
        .await?)
}

pub async fn batch_report(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<ImportBatchReportDto>>, ApiErrorResponse> {
    ok(state
        .import_batches
        .report(actor(&context), parse_batch_id(&id)?)
        .await?)
}

pub async fn rollback_batch(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(_): IdempotencyKey,
    Json(request): Json<RollbackImportBatchRequest>,
) -> Result<Json<ApiResponse<ImportBatchDto>>, ApiErrorResponse> {
    ok(state
        .import_batches
        .rollback(actor(&context), parse_batch_id(&id)?, request)
        .await?)
}
