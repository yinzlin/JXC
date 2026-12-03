use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use jxc_application::AppError;
use jxc_contracts::ApiError;
use jxc_domain::DomainError;

#[derive(Debug)]
pub struct ApiErrorResponse {
    pub status: StatusCode,
    pub body: ApiError,
}

impl IntoResponse for ApiErrorResponse {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

impl From<AppError> for ApiErrorResponse {
    fn from(error: AppError) -> Self {
        match error {
            AppError::Domain(DomainError::Validation(message)) => Self {
                status: StatusCode::BAD_REQUEST,
                body: ApiError::new("VALIDATION_ERROR", message),
            },
            AppError::Domain(DomainError::NotFound(message)) => Self {
                status: StatusCode::NOT_FOUND,
                body: ApiError::new("NOT_FOUND", message),
            },
            AppError::Domain(DomainError::InvalidState { actual, expected }) => Self {
                status: StatusCode::CONFLICT,
                body: ApiError::new(
                    "INVALID_STATE",
                    format!("当前状态 {actual}，期望 {expected}"),
                ),
            },
            AppError::Domain(DomainError::InsufficientStock {
                available,
                requested,
            }) => Self {
                status: StatusCode::CONFLICT,
                body: ApiError::new(
                    "INSUFFICIENT_STOCK",
                    format!("库存不足：当前 {available}，需要 {requested}"),
                ),
            },
            AppError::Domain(DomainError::Conflict(message)) => Self {
                status: StatusCode::CONFLICT,
                body: ApiError::new("CONFLICT", message),
            },
            AppError::Domain(DomainError::Infrastructure(message)) => {
                tracing::error!(error = %message, "domain-level infrastructure error");
                Self {
                    status: StatusCode::INTERNAL_SERVER_ERROR,
                    body: ApiError::new("INTERNAL_ERROR", "服务器内部错误"),
                }
            }
            AppError::Unauthorized => Self {
                status: StatusCode::UNAUTHORIZED,
                body: ApiError::new("UNAUTHORIZED", "登录状态无效或已过期"),
            },
            AppError::Forbidden => Self {
                status: StatusCode::FORBIDDEN,
                body: ApiError::new("FORBIDDEN", "当前角色无权执行该操作"),
            },
            AppError::Conflict(message) => Self {
                status: StatusCode::CONFLICT,
                body: ApiError::new("CONFLICT", message),
            },
            AppError::Infrastructure(message) => {
                tracing::error!(error = %message, "request failed");
                Self {
                    status: StatusCode::INTERNAL_SERVER_ERROR,
                    body: ApiError::new("INTERNAL_ERROR", "服务器内部错误"),
                }
            }
        }
    }
}
