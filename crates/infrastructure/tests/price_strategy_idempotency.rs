#![cfg(feature = "sqlite")]

use chrono::Utc;
use jxc_application::{AdminBootstrap, Migrator, PriceStrategyWritePort};
use jxc_domain::*;
use jxc_infrastructure::{
    SqliteAdminBootstrap, SqliteMigrator, SqlitePriceStrategyWriter, SqliteRepositories,
};
use rust_decimal::Decimal;
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn test_pool() -> SqlitePool {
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
    pool
}

/// 同一幂等键重放必须返回首次持久化的实体，而不是调用方新构造的未落库对象。
#[tokio::test]
async fn price_strategy_idempotent_replay_returns_original_entity() {
    let pool = test_pool().await;
    let tenant_id = TenantId::new();
    let user = User {
        id: UserId::new(),
        tenant_id,
        username: "admin".into(),
        password_hash: "unused".into(),
        display_name: "管理员".into(),
        role: Role::Admin,
        active: true,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    SqliteAdminBootstrap(pool.clone())
        .bootstrap_if_empty(tenant_id, "测试租户", &user)
        .await
        .unwrap();

    let product = Product::new(
        tenant_id,
        "SKU-PS-IDEM".into(),
        "幂等测试商品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    SqliteRepositories::new(pool.clone())
        .product_repository()
        .create(&product)
        .await
        .unwrap();

    let writer = SqlitePriceStrategyWriter::new(pool.clone());
    let strategy = PriceStrategy::new(
        tenant_id,
        PriceStrategyKind::Purchase,
        product.id,
        None,
        Some(PartnerRole::Supplier),
        Decimal::new(125000, 4),
        Utc::now(),
        None,
        Some("首次创建".into()),
    )
    .unwrap();

    let first = writer
        .create_strategy(&strategy, user.id, "ps-create-replay-001")
        .await
        .unwrap();
    let replay = writer
        .create_strategy(&strategy, user.id, "ps-create-replay-001")
        .await
        .unwrap();
    assert_eq!(first.id, replay.id);
    assert_eq!(first.price, replay.price);

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM price_strategies WHERE tenant_id=?1")
        .bind(tenant_id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1, "幂等重放不得插入第二条价格策略");

    let mut updated = replay.clone();
    updated
        .update(
            Decimal::new(150000, 4),
            Utc::now(),
            None,
            Some("首次修改".into()),
            true,
        )
        .unwrap();
    let first_update = writer
        .update_strategy(&updated, user.id, "ps-update-replay-001")
        .await
        .unwrap();

    let mut conflicting = updated.clone();
    conflicting
        .update(
            Decimal::new(999000, 4),
            Utc::now(),
            None,
            Some("不应生效".into()),
            true,
        )
        .unwrap();
    let replay_update = writer
        .update_strategy(&conflicting, user.id, "ps-update-replay-001")
        .await
        .unwrap();

    assert_eq!(first_update.price, replay_update.price);
    assert_eq!(first_update.remark, replay_update.remark);
    let saved_price: String =
        sqlx::query_scalar("SELECT price FROM price_strategies WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(first.id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(saved_price, "15.0000", "幂等重放不得覆盖已提交的修改");
}
