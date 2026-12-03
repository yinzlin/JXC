#![cfg(feature = "sqlite")]

use std::sync::Arc;

use jxc_application::{ActorContext, FoundationService, FoundationWritePort, Migrator};
use jxc_contracts::*;
use jxc_domain::*;
use jxc_infrastructure::{SqliteFoundationWriter, SqliteMigrator, SqliteRepositories};
use serde_json::json;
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
    pool
}

async fn bootstrap(pool: &sqlx::SqlitePool, name: &str) -> ActorContext {
    let tenant_id = TenantId::new();
    let user_id = UserId::new();
    sqlx::query("INSERT INTO tenants (id, name) VALUES (?1, ?2)")
        .bind(tenant_id.to_string())
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id, tenant_id, username, password_hash, display_name, role, active, created_at, updated_at) VALUES (?1,?2,?3,'unused','管理员','admin',1,datetime('now'),datetime('now'))",
    )
    .bind(user_id.to_string())
    .bind(tenant_id.to_string())
    .bind(format!("admin-{tenant_id}"))
    .execute(pool)
    .await
    .unwrap();
    ActorContext {
        tenant_id,
        user_id,
        role: Role::Admin,
    }
}

async fn create_product(
    repositories: &SqliteRepositories,
    actor: ActorContext,
    sku: &str,
) -> Product {
    let product = Product::new(
        actor.tenant_id,
        sku.into(),
        format!("食品-{sku}"),
        None,
        "件".into(),
    )
    .unwrap();
    repositories
        .product_repository()
        .create(&product)
        .await
        .unwrap();
    product
}

fn food_request() -> SaveFoodProductProfileRequest {
    SaveFoodProductProfileRequest {
        shelf_life_days: Some(180),
        capabilities: FoodCapabilities {
            track_batch: true,
            track_expiry: true,
            require_origin: true,
            require_quarantine: false,
        },
        storage_condition: Some("阴凉干燥".into()),
        origin: Some("中国".into()),
        allergens: Some("含大豆".into()),
        active: true,
    }
}

#[tokio::test]
async fn sqlite_food_extension_is_opt_in_idempotent_and_retains_data_when_disabled() {
    let pool = test_pool().await;
    let actor = bootstrap(&pool, "食品扩展租户").await;
    let repositories = Arc::new(SqliteRepositories::new(pool.clone()));
    let writer: Arc<dyn FoundationWritePort> = Arc::new(SqliteFoundationWriter::new(pool.clone()));
    let service = FoundationService::new(repositories.foundation_repository(), writer);
    let product = create_product(&repositories, actor, "FOOD-001").await;

    let initial = service.food_extension_state(actor).await.unwrap();
    assert!(!initial.enabled);
    assert!(initial.profiles.is_empty());
    assert_eq!(initial.capability_catalog.len(), 4);

    let error = service
        .save_food_product_profile(actor, product.id, food_request(), "food-disabled-0001")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("尚未启用"));
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM food_product_profiles")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);

    service
        .save_setting(
            actor,
            SaveSystemSettingRequest {
                setting_key: FOOD_EXTENSION_SETTING_KEY.into(),
                value: json!(true),
                description: Some("启用食品行业扩展".into()),
            },
            "food-enable-00001",
        )
        .await
        .unwrap();
    assert!(
        service
            .save_setting(
                actor,
                SaveSystemSettingRequest {
                    setting_key: FOOD_EXTENSION_SETTING_KEY.into(),
                    value: json!("true"),
                    description: None,
                },
                "food-invalid-0001",
            )
            .await
            .is_err()
    );

    let mut replay_request = food_request();
    replay_request.shelf_life_days = Some(999);
    let saved = service
        .save_food_product_profile(actor, product.id, food_request(), "food-profile-00001")
        .await
        .unwrap();
    let replayed = service
        .save_food_product_profile(actor, product.id, replay_request, "food-profile-00001")
        .await
        .unwrap();
    assert_eq!(saved.id, replayed.id);
    assert_eq!(replayed.shelf_life_days, Some(180));
    assert!(replayed.capabilities.track_batch);
    assert_eq!(replayed.origin.as_deref(), Some("中国"));

    let mut update = food_request();
    update.shelf_life_days = Some(365);
    update.allergens = Some("含花生".into());
    let updated = service
        .save_food_product_profile(actor, product.id, update, "food-profile-00002")
        .await
        .unwrap();
    assert_eq!(updated.id, saved.id);
    assert_eq!(updated.shelf_life_days, Some(365));
    assert_eq!(updated.allergens.as_deref(), Some("含花生"));

    service
        .save_setting(
            actor,
            SaveSystemSettingRequest {
                setting_key: FOOD_EXTENSION_SETTING_KEY.into(),
                value: json!(false),
                description: None,
            },
            "food-disable-0001",
        )
        .await
        .unwrap();
    let disabled = service.food_extension_state(actor).await.unwrap();
    assert!(!disabled.enabled);
    assert!(disabled.profiles.is_empty());
    assert!(
        repositories
            .foundation_repository()
            .food_product_profile(actor.tenant_id, product.id)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn sqlite_food_extension_rejects_cross_tenant_product_references() {
    let pool = test_pool().await;
    let actor_a = bootstrap(&pool, "食品租户 A").await;
    let actor_b = bootstrap(&pool, "食品租户 B").await;
    let repositories = Arc::new(SqliteRepositories::new(pool));
    let writer: Arc<dyn FoundationWritePort> =
        Arc::new(SqliteFoundationWriter::new(repositories.pool().clone()));
    let service = FoundationService::new(repositories.foundation_repository(), writer);
    let product_a = create_product(&repositories, actor_a, "FOOD-A").await;

    for actor in [actor_a, actor_b] {
        service
            .save_setting(
                actor,
                SaveSystemSettingRequest {
                    setting_key: FOOD_EXTENSION_SETTING_KEY.into(),
                    value: json!(true),
                    description: None,
                },
                &format!("food-enable-{}", actor.tenant_id),
            )
            .await
            .unwrap();
    }

    let error = service
        .save_food_product_profile(actor_b, product_a.id, food_request(), "food-cross-000001")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("不属于当前租户"));
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM food_product_profiles")
        .fetch_one(repositories.pool())
        .await
        .unwrap();
    assert_eq!(count, 0);
}
