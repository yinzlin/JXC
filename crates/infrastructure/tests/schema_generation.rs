mod support;

use std::collections::BTreeSet;

use jxc_application::{AppError, Migrator};

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn legacy_sqlite_database_is_rejected_without_mutation() {
    use jxc_infrastructure::SqliteMigrator;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::query("CREATE TABLE products (id TEXT PRIMARY KEY, tenant_id TEXT NOT NULL)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO products (id, tenant_id) VALUES ('product-1', 'tenant-1')")
        .execute(&pool)
        .await
        .unwrap();

    let error = SqliteMigrator(pool.clone()).migrate().await.unwrap_err();
    assert!(
        matches!(error, AppError::Infrastructure(_)),
        "旧库必须以基础设施错误拒绝"
    );
    let message = error.to_string();
    assert!(message.contains("未修改数据库"), "{message}");
    assert!(message.contains("SQLITE_PATH"), "{message}");

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM products")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1, "守卫不得删除或清空旧表");
    let migration_table: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='_sqlx_migrations'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(migration_table, 0, "拒绝前不得执行任何迁移");
}

#[cfg(feature = "postgres")]
#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn concurrent_postgres_migrations_and_generation_checks_agree_on_v2_database() {
    use jxc_infrastructure::{PgMigrator, generation::ensure_postgres_generation};
    use sqlx::PgPool;

    let url = support::postgres_test_database_url("JXC_INFRA_TEST_DATABASE_URL");
    let pool = PgPool::connect(&url).await.unwrap();
    sqlx::query("DROP SCHEMA IF EXISTS public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();

    // One replica migrates while another only runs the startup guard. The
    // advisory lock must make the observer wait for the generation marker and
    // never classify the partially migrated v2 schema as legacy.
    let migrator_pool = pool.clone();
    let migrating = tokio::spawn(async move { PgMigrator(migrator_pool).migrate().await });
    let mut guards = Vec::new();
    for _ in 0..4 {
        let observer = pool.clone();
        guards.push(tokio::spawn(async move {
            ensure_postgres_generation(&observer).await
        }));
    }
    migrating.await.unwrap().unwrap();
    for guard in guards {
        guard.await.unwrap().unwrap();
    }

    let version: i64 = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(version, 46);
    let generation: i32 =
        sqlx::query_scalar("SELECT generation FROM _jxc_schema_generation WHERE id=1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(generation, 2);
    pool.close().await;
}

#[cfg(feature = "postgres")]
#[tokio::test]
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn legacy_postgres_database_is_rejected_without_mutation() {
    use jxc_infrastructure::PgMigrator;
    use sqlx::PgPool;

    let url = support::postgres_test_database_url("JXC_INFRA_TEST_DATABASE_URL");
    let pool = PgPool::connect(&url).await.unwrap();
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE TABLE products (id UUID PRIMARY KEY, tenant_id UUID NOT NULL)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO products (id, tenant_id) VALUES (gen_random_uuid(), gen_random_uuid())",
    )
    .execute(&pool)
    .await
    .unwrap();

    let error = PgMigrator(pool.clone()).migrate().await.unwrap_err();
    assert!(matches!(error, AppError::Infrastructure(_)));
    assert!(error.to_string().contains("未修改数据库"));
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM products")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let migration_table: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables \
         WHERE table_schema='public' AND table_name='_sqlx_migrations'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(migration_table, 0);
}

#[test]
fn postgres_and_sqlite_migration_versions_match() {
    let pg = migration_versions(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../migrations-v2/postgres"
    ));
    let sqlite = migration_versions(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../migrations-v2/sqlite"
    ));
    assert_eq!(pg, sqlite, "双引擎迁移必须同版本提交");
    assert!(pg.contains(&0), "必须包含 schema generation 0000");
}

fn migration_versions(directory: &str) -> BTreeSet<i64> {
    std::fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("读取迁移目录 {directory} 失败: {error}"))
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|extension| extension != "sql") {
                return None;
            }
            let file_name = path.file_name().unwrap().to_string_lossy();
            let version = file_name
                .split_once('_')
                .unwrap_or_else(|| panic!("迁移文件名缺少版本号: {file_name}"))
                .0
                .parse::<i64>()
                .unwrap_or_else(|error| panic!("迁移版本号无效: {file_name}: {error}"));
            Some(version)
        })
        .collect()
}
