use jxc_domain::DomainError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error(transparent)]
    Domain(#[from] DomainError),

    #[error("未认证")]
    Unauthorized,

    #[error("无权限执行该操作")]
    Forbidden,

    #[error("{0}")]
    Conflict(String),

    #[error("基础设施错误: {0}")]
    Infrastructure(String),
}

impl AppError {
    pub fn infrastructure(message: impl Into<String>) -> Self {
        Self::Infrastructure(message.into())
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::Conflict(message.into())
    }

    pub fn validation(message: impl Into<String>) -> Self {
        Self::Domain(DomainError::validation(message))
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::Domain(DomainError::not_found(message))
    }
}
