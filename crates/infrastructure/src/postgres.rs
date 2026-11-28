use async_trait::async_trait;
use sqlx::PgPool;

use jxc_application::{AdminBootstrap, AppError, DatabaseHealth, Migrator};
use jxc_domain::{TenantId, User};

pub struct PgDatabase(pub PgPool);

#[async_trait]
impl DatabaseHealth for PgDatabase {
    async fn ping(&self) -> Result<(), AppError> {
        sqlx::query_scalar::<_, i32>("SELECT 1")
            .fetch_one(&self.0)
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        Ok(())
    }
}

pub struct PgMigrator(pub PgPool);

#[async_trait]
impl Migrator for PgMigrator {
    async fn migrate(&self) -> Result<(), AppError> {
        sqlx::migrate!("../../migrations")
            .run(&self.0)
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))
    }
}

pub struct PgAdminBootstrap(pub PgPool);

#[async_trait]
impl AdminBootstrap for PgAdminBootstrap {
    async fn bootstrap_if_empty(
        &self,
        tenant_id: TenantId,
        tenant_name: &str,
        user: &User,
    ) -> Result<(), AppError> {
        let mut transaction = self
            .0
            .begin()
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        sqlx::query("SELECT pg_advisory_xact_lock(1936029294, 1)")
            .execute(&mut *transaction)
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        let user_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&mut *transaction)
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        if user_count > 0 {
            return Ok(());
        }

        sqlx::query("INSERT INTO tenants (id, name) VALUES ($1,$2)")
            .bind(tenant_id.as_uuid())
            .bind(tenant_name)
            .execute(&mut *transaction)
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        sqlx::query(
            r#"INSERT INTO users
                (id, tenant_id, username, password_hash, display_name, role, active, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,'admin',true,$6,$7)"#,
        )
        .bind(user.id.as_uuid())
        .bind(user.tenant_id.as_uuid())
        .bind(&user.username)
        .bind(&user.password_hash)
        .bind(&user.display_name)
        .bind(user.created_at)
        .bind(user.updated_at)
        .execute(&mut *transaction)
        .await
        .map_err(|error| AppError::infrastructure(error.to_string()))?;
        transaction
            .commit()
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))
    }
}
