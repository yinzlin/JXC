use std::sync::Arc;

use chrono::{Duration, Utc};
use rand::Rng;
use sha2::{Digest, Sha256};

use jxc_contracts::{CurrentUser, LoginResponse};
use jxc_domain::{Role, Session, SessionRepository, TenantId, User, UserId, UserRepository};

use crate::{AppError, PasswordHasher};

#[derive(Debug, Clone, Copy)]
pub struct ActorContext {
    pub user_id: UserId,
    pub tenant_id: TenantId,
    pub role: Role,
}

pub struct AuthService {
    users: Arc<dyn UserRepository>,
    sessions: Arc<dyn SessionRepository>,
    password_hasher: Arc<dyn PasswordHasher>,
    session_ttl_hours: i64,
}

impl AuthService {
    pub fn new(
        users: Arc<dyn UserRepository>,
        sessions: Arc<dyn SessionRepository>,
        password_hasher: Arc<dyn PasswordHasher>,
        session_ttl_hours: i64,
    ) -> Self {
        Self {
            users,
            sessions,
            password_hasher,
            session_ttl_hours,
        }
    }

    pub async fn login(
        &self,
        username: &str,
        password: &str,
    ) -> Result<(LoginResponse, String), AppError> {
        let user = self
            .users
            .find_by_username(username.trim())
            .await?
            .ok_or(AppError::Unauthorized)?;
        if !user.active || !self.password_hasher.verify(password, &user.password_hash)? {
            return Err(AppError::Unauthorized);
        }

        let mut bytes = [0_u8; 32];
        rand::rng().fill_bytes(&mut bytes);
        let token = hex_encode(&bytes);
        let session = Session {
            id: jxc_domain::SessionId::new(),
            user_id: user.id,
            token_hash: hash_token(&token),
            expires_at: Utc::now() + Duration::hours(self.session_ttl_hours),
            created_at: Utc::now(),
        };
        self.sessions.create(&session).await?;
        let response = LoginResponse {
            user: CurrentUser {
                id: user.id.as_uuid(),
                tenant_id: user.tenant_id.as_uuid(),
                username: user.username,
                display_name: user.display_name,
                role: user.role.as_str().into(),
            },
            expires_at: session.expires_at,
        };
        Ok((response, token))
    }

    pub async fn change_password(
        &self,
        user_id: UserId,
        current_password: &str,
        new_password: &str,
    ) -> Result<(), AppError> {
        validate_new_password(current_password, new_password)?;
        let user = self
            .users
            .find_by_id(user_id)
            .await?
            .ok_or(AppError::Unauthorized)?;
        if !user.active
            || !self
                .password_hasher
                .verify(current_password, &user.password_hash)?
        {
            return Err(AppError::Unauthorized);
        }
        let password_hash = self.password_hasher.hash(new_password)?;
        self.users.update_password(user.id, &password_hash).await?;
        self.sessions.delete_for_user(user.id).await?;
        Ok(())
    }

    pub async fn logout(&self, session_id: jxc_domain::SessionId) -> Result<(), AppError> {
        self.sessions.delete(session_id).await?;
        Ok(())
    }

    pub async fn cleanup_sessions(&self) -> Result<u64, AppError> {
        Ok(self.sessions.delete_expired().await?)
    }
}

pub fn hash_token(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex_encode(&hasher.finalize())
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn validate_new_password(current_password: &str, new_password: &str) -> Result<(), AppError> {
    let length = new_password.chars().count();
    if !(12..=128).contains(&length) {
        return Err(AppError::Conflict(
            "新密码长度必须为 12 到 128 个字符".into(),
        ));
    }
    if new_password == current_password {
        return Err(AppError::Conflict("新密码不能与当前密码相同".into()));
    }
    if new_password.chars().all(char::is_whitespace) {
        return Err(AppError::Conflict("新密码不能全部为空白字符".into()));
    }
    Ok(())
}

pub fn ensure_admin_role(role: Role) -> Result<(), AppError> {
    if role == Role::Admin {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

pub fn user_from_domain(user: &User) -> CurrentUser {
    CurrentUser {
        id: user.id.as_uuid(),
        tenant_id: user.tenant_id.as_uuid(),
        username: user.username.clone(),
        display_name: user.display_name.clone(),
        role: user.role.as_str().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::validate_new_password;

    #[test]
    fn validates_production_password_policy() {
        assert!(validate_new_password("old-password", "new-password-123").is_ok());
        assert!(validate_new_password("same-password", "same-password").is_err());
        assert!(validate_new_password("old-password", "short").is_err());
        assert!(validate_new_password("old-password", &"密".repeat(129)).is_err());
        assert!(validate_new_password("old-password", "            ").is_err());
    }
}
