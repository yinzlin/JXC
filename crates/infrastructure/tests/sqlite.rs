#![cfg(feature = "sqlite")]

use std::sync::Arc;

use jxc_application::{
    AdminBootstrap, AuthService, InventoryWritePort, Migrator, OutboxRepository, PasswordHasher,
};
use jxc_domain::*;
use jxc_infrastructure::{
    Argon2PasswordHasher, SqliteAdminBootstrap, SqliteInventoryWriter, SqliteMigrator,
    SqliteOutboxRepository, SqliteRepositories,
};
use rust_decimal::Decimal;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn test_pool() -> sqlx::SqlitePool {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    SqliteMigrator(pool.clone()).migrate().await.unwrap();
    SqliteMigrator(pool.clone()).migrate().await.unwrap();
    pool
}

async fn bootstrap(pool: &sqlx::SqlitePool) -> (TenantId, UserId) {
    let tenant_id = TenantId::new();
    let password_hash = Argon2PasswordHasher.hash("test-password").unwrap();
    let user = User {
        id: UserId::new(),
        tenant_id,
        username: "admin".into(),
        password_hash,
        display_name: "管理员".into(),
        role: Role::Admin,
        active: true,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    SqliteAdminBootstrap(pool.clone())
        .bootstrap_if_empty(tenant_id, "测试租户", &user)
        .await
        .unwrap();
    SqliteAdminBootstrap(pool.clone())
        .bootstrap_if_empty(TenantId::new(), "重复租户", &user)
        .await
        .unwrap();
    (tenant_id, user.id)
}

#[tokio::test]
async fn sqlite_repositories_writers_constraints_and_outbox() {
    let pool = test_pool().await;
    let (tenant_id, user_id) = bootstrap(&pool).await;
    let user_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    let tenant_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tenants")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((tenant_count, user_count), (1, 1));

    let repositories = SqliteRepositories::new(pool.clone());
    let auth = AuthService::new(
        repositories.user_repository(),
        repositories.session_repository(),
        Arc::new(Argon2PasswordHasher),
        12,
    );
    let (login, token) = auth.login("admin", "test-password").await.unwrap();
    assert_eq!(login.user.id, user_id.as_uuid());
    assert_eq!(login.user.tenant_id, tenant_id.as_uuid());
    assert!(!token.is_empty());

    let product = Product::new(
        tenant_id,
        "SKU-SQLITE".into(),
        "SQLite 商品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    repositories
        .product_repository()
        .create(&product)
        .await
        .unwrap();
    assert!(
        repositories
            .product_repository()
            .find(tenant_id, product.id)
            .await
            .unwrap()
            .is_some()
    );

    let tenant_b = TenantId::new();
    sqlx::query("INSERT INTO tenants (id, name) VALUES (?1, 'B')")
        .bind(tenant_b.to_string())
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        repositories
            .product_repository()
            .find(tenant_b, product.id)
            .await
            .unwrap()
            .is_none()
    );
    let other_tenant_product = Product::new(
        tenant_b,
        "SKU-SQLITE".into(),
        "另一租户商品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    repositories
        .product_repository()
        .create(&other_tenant_product)
        .await
        .unwrap();

    let duplicate = Product::new(
        tenant_id,
        "SKU-SQLITE".into(),
        "重复商品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    assert!(
        repositories
            .product_repository()
            .create(&duplicate)
            .await
            .is_err()
    );

    let warehouse =
        Warehouse::new(tenant_id, "WH-SQLITE".into(), "SQLite 仓库".into(), None).unwrap();
    repositories
        .warehouse_repository()
        .create(&warehouse)
        .await
        .unwrap();
    let inventory = SqliteInventoryWriter::new(pool.clone());
    let first = inventory
        .adjust(
            tenant_id,
            warehouse.id,
            product.id,
            Decimal::from(5),
            None,
            Some("initial".into()),
            "adjust-in",
        )
        .await
        .unwrap();
    assert_eq!(first.quantity, Decimal::from(5));
    let replay = inventory
        .adjust(
            tenant_id,
            warehouse.id,
            product.id,
            Decimal::from(5),
            None,
            Some("initial".into()),
            "adjust-in",
        )
        .await
        .unwrap();
    assert_eq!(replay.quantity, Decimal::from(5));
    let second = inventory
        .adjust(
            tenant_id,
            warehouse.id,
            product.id,
            Decimal::from(-2),
            None,
            Some("pick".into()),
            "adjust-out",
        )
        .await
        .unwrap();
    assert_eq!(second.quantity, Decimal::from(3));
    assert!(
        inventory
            .adjust(
                tenant_id,
                warehouse.id,
                product.id,
                Decimal::from(-10),
                None,
                Some("insufficient".into()),
                "insufficient",
            )
            .await
            .is_err()
    );

    let movement_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stock_movements")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(movement_count, 2);
    assert!(
        sqlx::query("UPDATE stock_movements SET note='mutated'")
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM stock_movements")
            .execute(&pool)
            .await
            .is_err()
    );

    let outbox = SqliteOutboxRepository::new(pool.clone());
    let pending = outbox.fetch_pending(10).await.unwrap();
    assert_eq!(pending.len(), 2);
    outbox.mark_processed(&pending[0].id).await.unwrap();
    assert_eq!(outbox.fetch_pending(10).await.unwrap().len(), 1);

    let stored_user = repositories
        .user_repository()
        .find_by_id(user_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored_user.tenant_id, tenant_id);

    let (_, old_token) = auth.login("admin", "test-password").await.unwrap();
    assert!(matches!(
        auth.change_password(user_id, "wrong-password", "new-test-password")
            .await,
        Err(jxc_application::AppError::Unauthorized)
    ));
    auth.change_password(user_id, "test-password", "new-test-password")
        .await
        .unwrap();
    assert!(
        repositories
            .session_repository()
            .find_by_token_hash(&jxc_application::hash_token(&old_token))
            .await
            .unwrap()
            .is_none()
    );
    assert!(auth.login("admin", "test-password").await.is_err());
    assert!(auth.login("admin", "new-test-password").await.is_ok());
    pool.close().await;
}
