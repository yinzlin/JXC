//! Schema generation guards for the incompatible v2 refactor.
//!
//! v2 keeps the historical migrations untouched and starts from a copied baseline.
//! A database created by the old release must never be silently migrated or erased.

use jxc_application::AppError;

pub const SCHEMA_GENERATION: i32 = 2;
#[cfg(feature = "postgres")]
const LEGACY_TABLES: &[&str] = &["products", "purchase_orders", "sales_orders"];
#[cfg(feature = "postgres")]
const PG_GENERATION_LOCK_SQL: &str = "SELECT pg_advisory_xact_lock(1936029294, 2)";

fn legacy_database_error(engine: &str, detail: &str) -> AppError {
    AppError::infrastructure(format!(
        "检测到旧版 {engine} 数据库结构（{detail}）。v2 与旧库不兼容，已停止启动且未修改数据库。\
请先备份原数据库，再通过 SQLITE_PATH 或 DATABASE_URL 指向新的空数据库；禁止直接删除仍需保留的数据。"
    ))
}

#[cfg(feature = "sqlite")]
pub async fn ensure_sqlite_generation(pool: &sqlx::SqlitePool) -> Result<(), AppError> {
    let marker: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='_jxc_schema_generation'",
    )
    .fetch_one(pool)
    .await
    .map_err(|error| AppError::infrastructure(format!("读取 SQLite schema 标记失败: {error}")))?;

    if marker == 0 {
        let legacy: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master \
             WHERE type='table' AND name IN ('products','purchase_orders','sales_orders')",
        )
        .fetch_one(pool)
        .await
        .map_err(|error| {
            AppError::infrastructure(format!("读取 SQLite 旧版表结构失败: {error}"))
        })?;
        if legacy > 0 {
            return Err(legacy_database_error(
                "SQLite",
                "存在 products/purchase_orders/sales_orders 等旧表",
            ));
        }

        let migration_table: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='_sqlx_migrations'",
        )
        .fetch_one(pool)
        .await
        .map_err(|error| AppError::infrastructure(format!("读取 SQLite 迁移记录失败: {error}")))?;
        if migration_table > 0 {
            let applied: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations")
                .fetch_one(pool)
                .await
                .map_err(|error| {
                    AppError::infrastructure(format!("读取 SQLite 迁移版本失败: {error}"))
                })?;
            if applied > 0 {
                return Err(legacy_database_error("SQLite", "存在旧版迁移记录"));
            }
        }
        return Ok(());
    }

    let generation: i32 =
        sqlx::query_scalar("SELECT generation FROM _jxc_schema_generation WHERE id=1")
            .fetch_optional(pool)
            .await
            .map_err(|error| {
                AppError::infrastructure(format!("读取 SQLite schema 代际失败: {error}"))
            })?
            .ok_or_else(|| {
                AppError::infrastructure("SQLite schema 代际标记缺少 id=1 记录，拒绝继续")
            })?;
    if generation != SCHEMA_GENERATION {
        return Err(AppError::infrastructure(format!(
            "不支持的 SQLite schema 代际 {generation}，当前程序要求 {SCHEMA_GENERATION}"
        )));
    }
    Ok(())
}

#[cfg(feature = "postgres")]
pub async fn ensure_postgres_generation(pool: &sqlx::PgPool) -> Result<(), AppError> {
    let mut tx = pool.begin().await.map_err(|error| {
        AppError::infrastructure(format!("读取 PostgreSQL schema 代际失败: {error}"))
    })?;
    sqlx::query(PG_GENERATION_LOCK_SQL)
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            AppError::infrastructure(format!("获取 PostgreSQL schema 代际锁失败: {error}"))
        })?;
    ensure_postgres_generation_tx(&mut tx).await?;
    tx.commit()
        .await
        .map_err(|error| AppError::infrastructure(format!("提交 PostgreSQL 代际检查失败: {error}")))
}

/// Same check as [`ensure_postgres_generation`], but the caller already holds
/// the generation advisory lock and will keep the transaction open through
/// migration. Without this, a second API replica can observe `_sqlx_migrations`
/// rows while migration 0000 has not committed its generation marker yet and
/// misclassify a v2 database as legacy.
#[cfg(feature = "postgres")]
pub async fn ensure_postgres_generation_tx(tx: &mut sqlx::PgConnection) -> Result<(), AppError> {
    let marker: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables \
         WHERE table_schema='public' AND table_name='_jxc_schema_generation'",
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| {
        AppError::infrastructure(format!("读取 PostgreSQL schema 标记失败: {error}"))
    })?;

    if marker == 0 {
        let legacy: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM information_schema.tables \
             WHERE table_schema='public' AND table_name = ANY($1)",
        )
        .bind(LEGACY_TABLES)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| {
            AppError::infrastructure(format!("读取 PostgreSQL 旧版表结构失败: {error}"))
        })?;
        if legacy > 0 {
            return Err(legacy_database_error(
                "PostgreSQL",
                "存在 products/purchase_orders/sales_orders 等旧表",
            ));
        }

        let migration_table: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM information_schema.tables \
             WHERE table_schema='public' AND table_name='_sqlx_migrations'",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| {
            AppError::infrastructure(format!("读取 PostgreSQL 迁移记录失败: {error}"))
        })?;
        if migration_table > 0 {
            let applied: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations")
                .fetch_one(&mut *tx)
                .await
                .map_err(|error| {
                    AppError::infrastructure(format!("读取 PostgreSQL 迁移版本失败: {error}"))
                })?;
            if applied > 0 {
                return Err(legacy_database_error("PostgreSQL", "存在旧版迁移记录"));
            }
        }
        return Ok(());
    }

    let generation: i32 =
        sqlx::query_scalar("SELECT generation FROM _jxc_schema_generation WHERE id=1")
            .fetch_optional(&mut *tx)
            .await
            .map_err(|error| {
                AppError::infrastructure(format!("读取 PostgreSQL schema 代际失败: {error}"))
            })?
            .ok_or_else(|| {
                AppError::infrastructure("PostgreSQL schema 代际标记缺少 id=1 记录，拒绝继续")
            })?;
    if generation != SCHEMA_GENERATION {
        return Err(AppError::infrastructure(format!(
            "不支持的 PostgreSQL schema 代际 {generation}，当前程序要求 {SCHEMA_GENERATION}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn legacy_error_does_not_instruct_deletion() {
        let error = super::legacy_database_error("SQLite", "test");
        let message = error.to_string();
        assert!(message.contains("已停止启动且未修改数据库"));
        assert!(message.contains("备份"));
        assert!(!message.contains("请删除数据库"));
    }
}
