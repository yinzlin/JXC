use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::FromRow;
use uuid::Uuid;

use jxc_domain::*;

use crate::{error::database_to_domain, mapping::parse_role};

#[derive(Debug, FromRow)]
struct UserRow {
    id: Uuid,
    tenant_id: Uuid,
    username: String,
    password_hash: String,
    display_name: String,
    role: String,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<UserRow> for User {
    type Error = crate::error::InfraError;

    fn try_from(row: UserRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            username: row.username,
            password_hash: row.password_hash,
            display_name: row.display_name,
            role: parse_role(&row.role)?,
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

pub struct PgUserRepository {
    pool: sqlx::PgPool,
}

impl PgUserRepository {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl UserRepository for PgUserRepository {
    async fn create(&self, user: &User) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO users
                (id, tenant_id, username, password_hash, display_name, role, active, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)"#,
        )
        .bind(user.id.as_uuid())
        .bind(user.tenant_id.as_uuid())
        .bind(&user.username)
        .bind(&user.password_hash)
        .bind(&user.display_name)
        .bind(user.role.as_str())
        .bind(user.active)
        .bind(user.created_at)
        .bind(user.updated_at)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }

    async fn update_password(
        &self,
        user_id: UserId,
        password_hash: &str,
    ) -> Result<(), DomainError> {
        sqlx::query("UPDATE users SET password_hash=$1, updated_at=NOW() WHERE id=$2")
            .bind(password_hash)
            .bind(user_id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(())
    }

    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, DomainError> {
        let row = sqlx::query_as::<_, UserRow>(
            r#"SELECT id, tenant_id, username, password_hash, display_name, role, active, created_at, updated_at
               FROM users WHERE id=$1"#,
        )
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(|row| row.try_into().map_err(DomainError::from))
            .transpose()
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<User>, DomainError> {
        let row = sqlx::query_as::<_, UserRow>(
            r#"SELECT id, tenant_id, username, password_hash, display_name, role, active, created_at, updated_at
               FROM users WHERE username=$1"#,
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(|row| row.try_into().map_err(DomainError::from))
            .transpose()
    }

    async fn count(&self) -> Result<i64, DomainError> {
        sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)
    }
}

pub struct PgSessionRepository {
    pool: sqlx::PgPool,
}

impl PgSessionRepository {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl SessionRepository for PgSessionRepository {
    async fn create(&self, session: &Session) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO sessions (id, user_id, token_hash, expires_at, created_at)
               VALUES ($1,$2,$3,$4,$5)"#,
        )
        .bind(session.id.as_uuid())
        .bind(session.user_id.as_uuid())
        .bind(&session.token_hash)
        .bind(session.expires_at)
        .bind(session.created_at)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }

    async fn find_by_token_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<AuthenticatedUser>, DomainError> {
        let row = sqlx::query_as::<_, UserRow>(
            r#"SELECT u.id, u.tenant_id, u.username, u.password_hash, u.display_name, u.role,
                      u.active, u.created_at, u.updated_at
               FROM sessions s
               JOIN users u ON u.id = s.user_id
               WHERE s.token_hash=$1 AND s.expires_at > NOW() AND u.active = TRUE"#,
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let session_id: Uuid = sqlx::query_scalar(
            "SELECT id FROM sessions WHERE token_hash=$1 AND expires_at > NOW()",
        )
        .bind(token_hash)
        .fetch_one(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(Some(AuthenticatedUser {
            user: row.try_into()?,
            session_id: session_id.into(),
        }))
    }

    async fn delete(&self, id: SessionId) -> Result<(), DomainError> {
        sqlx::query("DELETE FROM sessions WHERE id=$1")
            .bind(id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(())
    }

    async fn delete_for_user(&self, user_id: UserId) -> Result<u64, DomainError> {
        let result = sqlx::query("DELETE FROM sessions WHERE user_id=$1")
            .bind(user_id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(result.rows_affected())
    }

    async fn delete_expired(&self) -> Result<u64, DomainError> {
        let result = sqlx::query("DELETE FROM sessions WHERE expires_at <= NOW()")
            .execute(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(result.rows_affected())
    }
}

pub struct PgAuditLogRepository {
    pool: sqlx::PgPool,
}

impl PgAuditLogRepository {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl AuditLogRepository for PgAuditLogRepository {
    async fn append(
        &self,
        id: AuditLogId,
        tenant_id: Option<TenantId>,
        user_id: Option<UserId>,
        action: &str,
        object_type: &str,
        object_id: Option<&str>,
        detail: serde_json::Value,
    ) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO audit_logs (id, tenant_id, user_id, action, object_type, object_id, detail)
               VALUES ($1,$2,$3,$4,$5,$6,$7)"#,
        )
        .bind(id.as_uuid())
        .bind(tenant_id.map(|value| value.as_uuid()))
        .bind(user_id.map(|value| value.as_uuid()))
        .bind(action)
        .bind(object_type)
        .bind(object_id)
        .bind(detail)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }
}
