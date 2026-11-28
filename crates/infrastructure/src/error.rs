use jxc_application::AppError;
use jxc_domain::DomainError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum InfraError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),

    #[error(transparent)]
    Domain(#[from] DomainError),

    #[error("{0}")]
    Message(String),
}

impl InfraError {
    pub fn message(message: impl std::fmt::Display) -> Self {
        Self::Message(message.to_string())
    }
}

impl From<InfraError> for AppError {
    fn from(value: InfraError) -> Self {
        match value {
            InfraError::Database(error) => {
                if let sqlx::Error::Database(database_error) = &error {
                    if database_error.is_unique_violation() {
                        return AppError::conflict("记录已存在或发生唯一性冲突");
                    }
                    if database_error.is_check_violation() {
                        return AppError::from(DomainError::validation(
                            database_error.message().to_string(),
                        ));
                    }
                    if database_error.is_foreign_key_violation() {
                        return AppError::from(DomainError::not_found("关联记录不存在"));
                    }
                }
                AppError::infrastructure(error.to_string())
            }
            InfraError::Domain(error) => AppError::from(error),
            InfraError::Message(message) => AppError::infrastructure(message),
        }
    }
}

impl From<InfraError> for DomainError {
    fn from(value: InfraError) -> Self {
        match value {
            InfraError::Database(error) => database_to_domain(error),
            InfraError::Domain(error) => error,
            InfraError::Message(message) => DomainError::conflict(message),
        }
    }
}

pub fn database_to_domain(error: sqlx::Error) -> DomainError {
    if let sqlx::Error::Database(database_error) = &error {
        if database_error.is_unique_violation() {
            return DomainError::conflict(database_error.message().to_string());
        }
        if database_error.is_check_violation() {
            return DomainError::validation(database_error.message().to_string());
        }
        if database_error.is_foreign_key_violation() {
            return DomainError::not_found(database_error.message().to_string());
        }
    }
    DomainError::conflict(error.to_string())
}
