use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DomainError {
    #[error("校验失败: {0}")]
    Validation(String),

    #[error("对象不存在: {0}")]
    NotFound(String),

    #[error("状态不允许: 当前 {actual}, 期望 {expected}")]
    InvalidState { actual: String, expected: String },

    #[error("库存不足: 当前 {available}, 需要 {requested}")]
    InsufficientStock {
        available: String,
        requested: String,
    },

    #[error("业务冲突: {0}")]
    Conflict(String),

    #[error("基础设施错误: {0}")]
    Infrastructure(String),
}

impl DomainError {
    pub fn validation(message: impl Into<String>) -> Self {
        Self::Validation(message.into())
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::NotFound(message.into())
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::Conflict(message.into())
    }

    pub fn infrastructure(message: impl Into<String>) -> Self {
        Self::Infrastructure(message.into())
    }
}
