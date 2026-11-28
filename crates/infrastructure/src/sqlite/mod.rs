mod outbox;
mod repositories;
mod support;
mod write;

use async_trait::async_trait;
use sqlx::SqlitePool;

use jxc_application::{AdminBootstrap, AppError, DatabaseHealth, Migrator};
use jxc_domain::{TenantId, User};

pub use outbox::SqliteOutboxRepository;
pub use repositories::SqliteRepositories;
pub use write::{
    SqliteInventoryWriter, SqliteMasterDataWriter, SqlitePurchaseOrderWriter,
    SqliteSalesOrderWriter,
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
        sqlx::migrate!("../../migrations-sqlite")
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
        transaction
            .commit()
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))
    }
}
