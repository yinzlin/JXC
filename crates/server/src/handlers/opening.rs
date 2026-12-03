use axum::{
    Json,
    extract::{Extension, State},
};
use jxc_application::ActorContext;
use jxc_contracts::{ApiResponse, InitializeOpeningRequest, OpeningInitializationDto};

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok},
    state::AppState,
};

pub async fn get_opening_initialization(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<Option<OpeningInitializationDto>>>, ApiErrorResponse> {
    ok(state.opening.latest(context.actor).await?)
}

pub async fn initialize_opening(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<InitializeOpeningRequest>,
) -> Result<Json<ApiResponse<OpeningInitializationDto>>, ApiErrorResponse> {
    let actor: ActorContext = context.actor;
    ok(state.opening.initialize(actor, request, &key).await?)
}
