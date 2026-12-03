use async_trait::async_trait;
use sqlx::PgPool;

use jxc_application::{AdminBootstrap, AppError, DatabaseHealth, Migrator};
use jxc_domain::{TenantId, User, default_dictionary_entries, default_system_settings};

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
        sqlx::query("INSERT INTO company_profiles (tenant_id, name) VALUES ($1,$2)")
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
        seed_foundation_defaults(&mut transaction, tenant_id, user.id).await?;
        transaction
            .commit()
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))
    }
}

async fn seed_foundation_defaults(
    transaction: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    user_id: jxc_domain::UserId,
) -> Result<(), AppError> {
    for entry in default_dictionary_entries(tenant_id) {
        sqlx::query(
            r#"INSERT INTO dictionary_entries
                (id, tenant_id, dictionary_type, code, name, sort_order, active)
               VALUES ($1,$2,$3,$4,$5,$6,true)
               ON CONFLICT (tenant_id, dictionary_type, code) DO NOTHING"#,
        )
        .bind(entry.id.as_uuid())
        .bind(entry.tenant_id.as_uuid())
        .bind(entry.dictionary_type.as_str())
        .bind(entry.code)
        .bind(entry.name)
        .bind(entry.sort_order)
        .execute(&mut *transaction)
        .await
        .map_err(|error| AppError::infrastructure(error.to_string()))?;
    }
    for setting in default_system_settings(tenant_id, Some(user_id)) {
        let value = serde_json::to_string(&setting.value)
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        sqlx::query(
            r#"INSERT INTO system_settings
                (id, tenant_id, setting_key, value_json, description, updated_by)
               VALUES ($1,$2,$3,$4,$5,$6)
               ON CONFLICT (tenant_id, setting_key) DO NOTHING"#,
        )
        .bind(setting.id)
        .bind(setting.tenant_id.as_uuid())
        .bind(setting.setting_key)
        .bind(value)
        .bind(setting.description)
        .bind(setting.updated_by.map(|id| id.as_uuid()))
        .execute(&mut *transaction)
        .await
        .map_err(|error| AppError::infrastructure(error.to_string()))?;
    }
    Ok(())
}
