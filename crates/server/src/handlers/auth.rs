use axum::{
    Json,
    extract::{Extension, State},
    http::{HeaderMap, HeaderValue, header},
};
use jxc_contracts::{ApiResponse, LoginRequest, LoginResponse};

use crate::{
    auth::{AuthContext, cleared_session_cookie, session_cookie},
    error::ApiErrorResponse,
    handlers::ok,
    state::AppState,
};

pub async fn login(
    State(state): State<AppState>,
    Json(request): Json<LoginRequest>,
) -> Result<(HeaderMap, Json<ApiResponse<LoginResponse>>), ApiErrorResponse> {
    let (response, token) = state
        .auth
        .login(&request.username, &request.password)
        .await
        .map_err(ApiErrorResponse::from)?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&session_cookie(
            &token,
            state.auth_session_ttl_seconds(),
            state.cookie_secure,
        )?)
        .map_err(|_| {
            ApiErrorResponse::from(jxc_application::AppError::Infrastructure(
                "无法生成会话 Cookie".into(),
            ))
        })?,
    );
    Ok((headers, Json(ApiResponse::new(response))))
}

pub async fn logout(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<(HeaderMap, Json<ApiResponse<serde_json::Value>>), ApiErrorResponse> {
    state
        .auth
        .logout(context.session_id)
        .await
        .map_err(ApiErrorResponse::from)?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cleared_session_cookie(state.cookie_secure)?).map_err(|_| {
            ApiErrorResponse::from(jxc_application::AppError::Infrastructure(
                "无法生成会话 Cookie".into(),
            ))
        })?,
    );
    Ok((
        headers,
        Json(ApiResponse::new(serde_json::json!({ "ok": true }))),
    ))
}

pub async fn me(
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<jxc_contracts::CurrentUser>>, ApiErrorResponse> {
    ok(context.user)
}

pub async fn permissions(
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<jxc_contracts::PermissionsDto>>, ApiErrorResponse> {
    ok(context.user.permissions())
}
