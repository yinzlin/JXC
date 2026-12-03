use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use jxc_application::{ActorContext, hash_token};
use jxc_contracts::{ApiError, CurrentUser};
use jxc_domain::{AuditLogId, SessionId};
use tracing::Instrument;

use crate::{error::ApiErrorResponse, state::AppState};

#[derive(Debug, Clone)]
pub struct AuthContext {
    pub actor: ActorContext,
    pub session_id: SessionId,
    pub user: CurrentUser,
}

#[derive(Debug, Clone)]
pub struct RequestId(pub String);

pub async fn request_context_middleware(mut request: Request, next: Next) -> Response {
    let request_id = request
        .headers()
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| {
            !value.is_empty() && value.len() <= 128 && !value.chars().any(char::is_control)
        })
        .map(str::to_owned)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let header_value = request_id
        .parse::<HeaderValue>()
        .expect("validated request id is a valid header value");
    request
        .headers_mut()
        .insert("x-request-id", header_value.clone());
    request
        .extensions_mut()
        .insert(RequestId(request_id.clone()));
    let mut response = next.run(request).await;
    response.headers_mut().insert("x-request-id", header_value);
    response
}

pub async fn auth_middleware(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path().to_owned();
    if is_login_path(&path) {
        let response = next.run(request).await;
        let request_id = headers
            .get("x-request-id")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        let detail = serde_json::json!({
            "method": "POST",
            "path": path,
            "status": response.status().as_u16(),
            "request_id": request_id,
        });
        if let Err(error) = state
            .audit_logs
            .append(
                AuditLogId::new(),
                None,
                None,
                "auth.login",
                "api",
                None,
                detail,
            )
            .await
        {
            tracing::warn!(%error, "failed to append login audit log");
        }
        return response;
    }
    if path == "/health/live" || path == "/health/ready" {
        return next.run(request).await;
    }

    let Some(token) = session_token(&headers) else {
        return ApiErrorResponse::from(jxc_application::AppError::Unauthorized).into_response();
    };
    let Some(authenticated) = state
        .sessions
        .find_by_token_hash(&hash_token(token))
        .await
        .ok()
        .flatten()
    else {
        return ApiErrorResponse::from(jxc_application::AppError::Unauthorized).into_response();
    };

    let user = authenticated.user;
    let context = AuthContext {
        actor: ActorContext {
            user_id: user.id,
            tenant_id: user.tenant_id,
            role: user.role,
        },
        session_id: authenticated.session_id,
        user: CurrentUser {
            id: user.id.as_uuid(),
            tenant_id: user.tenant_id.as_uuid(),
            username: user.username.clone(),
            display_name: user.display_name.clone(),
            role: user.role.as_str().into(),
        },
    };
    let request_id = request
        .extensions()
        .get::<RequestId>()
        .map(|value| value.0.clone())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let object_id = audit_object_id(&path);
    let audit_context = context.clone();
    request.extensions_mut().insert(context);
    let span = tracing::info_span!(
        "http.request",
        request_id = %request_id,
        tenant_id = %audit_context.actor.tenant_id,
        user_id = %audit_context.actor.user_id,
        method = %method,
        path = %path,
    );
    async move {
        let response = next.run(request).await;
        if method != axum::http::Method::GET {
            let detail = serde_json::json!({
                "method": method.as_str(),
                "path": path,
                "status": response.status().as_u16(),
                "request_id": request_id,
            });
            if let Err(error) = state
                .audit_logs
                .append(
                    AuditLogId::new(),
                    Some(audit_context.actor.tenant_id),
                    Some(audit_context.actor.user_id),
                    "http.write",
                    "api",
                    object_id.as_deref(),
                    detail,
                )
                .await
            {
                tracing::warn!(%error, "failed to append audit log");
            }
        }
        response
    }
    .instrument(span)
    .await
}

fn is_login_path(path: &str) -> bool {
    matches!(path, "/api/auth/login" | "/auth/login")
}

fn audit_object_id(path: &str) -> Option<String> {
    path.split('/')
        .find(|value| uuid::Uuid::parse_str(value).is_ok())
        .map(str::to_owned)
}

fn session_token(headers: &HeaderMap) -> Option<&str> {
    let cookies = headers.get(header::COOKIE)?.to_str().ok()?;
    cookies
        .split(';')
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find(|(name, _)| *name == "jxc_session")
        .map(|(_, value)| value)
}

pub fn session_cookie(token: &str, max_age: i64, secure: bool) -> Result<String, ApiErrorResponse> {
    let secure = if secure { "; Secure" } else { "" };
    format!("jxc_session={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}{secure}")
        .parse()
        .map_err(|_| jxc_application::AppError::Infrastructure("无法生成会话 Cookie".into()).into())
}

pub fn cleared_session_cookie(secure: bool) -> Result<String, ApiErrorResponse> {
    let secure = if secure { "; Secure" } else { "" };
    format!("jxc_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0{secure}")
        .parse()
        .map_err(|_| jxc_application::AppError::Infrastructure("无法生成会话 Cookie".into()).into())
}

pub async fn health_live() -> impl IntoResponse {
    Json(serde_json::json!({ "status": "ok" }))
}

pub async fn health_ready(State(state): State<AppState>) -> Response {
    match state.database.ping().await {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "ready" })),
        )
            .into_response(),
        Err(error) => {
            tracing::warn!(%error, "readiness check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(ApiError::new("NOT_READY", "数据库暂不可用")),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{audit_object_id, is_login_path};

    #[test]
    fn recognizes_login_inside_nested_api_router() {
        assert!(is_login_path("/api/auth/login"));
        assert!(is_login_path("/auth/login"));
        assert!(!is_login_path("/api/auth/logout"));
    }

    #[test]
    fn extracts_resource_id_from_action_path() {
        let id = uuid::Uuid::new_v4().to_string();
        assert_eq!(
            audit_object_id(&format!("/api/purchase-orders/{id}/receive")),
            Some(id)
        );
        assert_eq!(audit_object_id("/api/purchase-orders"), None);
    }
}
