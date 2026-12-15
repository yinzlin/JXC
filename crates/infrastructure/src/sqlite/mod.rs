mod catalog;
mod foundation;
mod foundation_write;
mod opening;
mod opening_write;
mod outbox;
mod price_strategy;
mod repositories;
pub(crate) mod support;
pub(crate) mod write;

use async_trait::async_trait;
use sqlx::SqlitePool;

use jxc_application::{AdminBootstrap, AppError, DatabaseHealth, Migrator};
use jxc_domain::{TenantId, User, default_dictionary_entries, default_system_settings};

pub use catalog::SqliteCatalogRepository;
pub use foundation_write::SqliteFoundationWriter;
pub use opening::SqliteOpeningRepository;
pub use opening_write::SqliteOpeningWriter;
pub use outbox::SqliteOutboxRepository;
pub use price_strategy::SqlitePriceStrategyRepository;
pub use repositories::SqliteRepositories;
pub(crate) use repositories::map_product;
pub use write::{
    SqliteCatalogWriter, SqliteInventoryWriter, SqliteMasterDataWriter, SqlitePriceStrategyWriter,
    SqlitePurchaseOrderWriter, SqliteSalesOrderWriter,
};

pub struct SqliteDatabase(pub SqlitePool);

#[async_trait]
impl DatabaseHealth for SqliteDatabase {
    async fn ping(&self) -> Result<(), AppError> {
        sqlx::query_scalar::<_, i32>("SELECT 1")
            .fetch_one(&self.0)
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        Ok(())
    }
}

pub struct SqliteMigrator(pub SqlitePool);

#[async_trait]
impl Migrator for SqliteMigrator {
    async fn migrate(&self) -> Result<(), AppError> {
        crate::generation::ensure_sqlite_generation(&self.0).await?;
        sqlx::migrate!("../../migrations-v2/sqlite")
            .run(&self.0)
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))
    }
}

pub struct SqliteAdminBootstrap(pub SqlitePool);

#[async_trait]
impl AdminBootstrap for SqliteAdminBootstrap {
    async fn bootstrap_if_empty(
        &self,
        tenant_id: TenantId,
        tenant_name: &str,
        user: &User,
    ) -> Result<(), AppError> {
        let mut transaction = self
            .0
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        let user_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&mut *transaction)
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        if user_count > 0 {
            return Ok(());
        }
        if user.tenant_id != tenant_id {
            return Err(AppError::infrastructure("管理员用户与初始化租户不匹配"));
        }

        sqlx::query("INSERT INTO tenants (id, name) VALUES (?1, ?2)")
            .bind(tenant_id.to_string())
            .bind(tenant_name)
            .execute(&mut *transaction)
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        sqlx::query("INSERT INTO company_profiles (tenant_id, name) VALUES (?1, ?2)")
            .bind(tenant_id.to_string())
            .bind(tenant_name)
            .execute(&mut *transaction)
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        sqlx::query(
            r#"INSERT INTO users
                (id, tenant_id, username, password_hash, display_name, role, active, created_at, updated_at)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"#,
        )
        .bind(user.id.to_string())
        .bind(user.tenant_id.to_string())
        .bind(&user.username)
        .bind(&user.password_hash)
        .bind(&user.display_name)
        .bind(user.role.as_str())
        .bind(i64::from(user.active))
        .bind(support::timestamp(user.created_at))
        .bind(support::timestamp(user.updated_at))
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
    transaction: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    user_id: jxc_domain::UserId,
) -> Result<(), AppError> {
    for entry in default_dictionary_entries(tenant_id) {
        sqlx::query(
            r#"INSERT INTO dictionary_entries
                (id, tenant_id, dictionary_type, code, name, sort_order, active)
               VALUES (?1,?2,?3,?4,?5,?6,1)
               ON CONFLICT (tenant_id, dictionary_type, code) DO NOTHING"#,
        )
        .bind(entry.id.as_uuid().to_string())
        .bind(entry.tenant_id.to_string())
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
               VALUES (?1,?2,?3,?4,?5,?6)
               ON CONFLICT (tenant_id, setting_key) DO NOTHING"#,
        )
        .bind(setting.id.to_string())
        .bind(setting.tenant_id.to_string())
        .bind(setting.setting_key)
        .bind(value)
        .bind(setting.description)
        .bind(setting.updated_by.map(|id| id.to_string()))
        .execute(&mut *transaction)
        .await
        .map_err(|error| AppError::infrastructure(error.to_string()))?;
    }
    Ok(())
}
