use axum::{
    Json,
    extract::{Extension, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
};
use jxc_application::AppError;
use jxc_contracts::{ApiError, ApiResponse, ChangePasswordRequest, LoginRequest, LoginResponse};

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
        .map_err(map_login_error)?;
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

fn map_login_error(error: AppError) -> ApiErrorResponse {
    match error {
        AppError::Unauthorized => ApiErrorResponse {
            status: StatusCode::UNAUTHORIZED,
            body: ApiError::new("INVALID_CREDENTIALS", "用户名或密码错误"),
        },
        other => other.into(),
    }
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

pub async fn change_password(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Json(request): Json<ChangePasswordRequest>,
) -> Result<(HeaderMap, Json<ApiResponse<serde_json::Value>>), ApiErrorResponse> {
    state
        .auth
        .change_password(
            context.actor.user_id,
            &request.current_password,
            &request.new_password,
        )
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

#[cfg(test)]
mod tests {
    use super::map_login_error;
    use axum::http::StatusCode;
    use jxc_application::AppError;

    #[test]
    fn invalid_credentials_have_a_login_specific_message() {
        let error = map_login_error(AppError::Unauthorized);
        assert_eq!(error.status, StatusCode::UNAUTHORIZED);
        assert_eq!(error.body.code, "INVALID_CREDENTIALS");
        assert_eq!(error.body.message, "用户名或密码错误");
    }

    #[test]
    fn infrastructure_failures_are_not_reported_as_invalid_credentials() {
        let error = map_login_error(AppError::Infrastructure("database unavailable".into()));
        assert_eq!(error.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(error.body.code, "INTERNAL_ERROR");
    }
}
