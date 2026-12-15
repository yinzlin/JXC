#![cfg(feature = "postgres")]

mod support;

use std::sync::Arc;

use jxc_application::{ActorContext, FoundationService, FoundationWritePort, Migrator};
use jxc_contracts::*;
use jxc_domain::*;
use jxc_infrastructure::{PgFoundationWriter, PgMigrator, PgRepositories};
use serde_json::json;
use sqlx::PgPool;

fn database_url() -> String {
    support::postgres_test_database_url("JXC_INFRA_TEST_DATABASE_URL")
}

async fn bootstrap(pool: &PgPool, name: &str) -> (ActorContext, ProductId) {
    let tenant_id = TenantId::new();
    let user_id = UserId::new();
    sqlx::query("INSERT INTO tenants (id, name) VALUES ($1, $2)")
        .bind(tenant_id.as_uuid())
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id, tenant_id, username, password_hash, display_name, role, active) VALUES ($1,$2,$3,'unused','管理员','admin',true)",
    )
    .bind(user_id.as_uuid())
    .bind(tenant_id.as_uuid())
    .bind(format!("admin-{tenant_id}"))
    .execute(pool)
    .await
    .unwrap();
    let product = Product::new(
        tenant_id,
        format!("FOOD-{tenant_id}"),
        "测试食品".into(),
        None,
        "件".into(),
    )
    .unwrap();
    let product_id = product.id;
    PgRepositories::new(pool.clone())
        .product_repository()
        .create(&product)
        .await
        .unwrap();
    (
        ActorContext {
            tenant_id,
            user_id,
            role: Role::Admin,
        },
        product_id,
    )
}

fn request() -> SaveFoodProductProfileRequest {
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
#[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
async fn postgres_food_extension_is_opt_in_idempotent_and_tenant_scoped() {
    let pool = PgPool::connect(&database_url()).await.unwrap();
    sqlx::query("DROP SCHEMA IF EXISTS public CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .unwrap();
    PgMigrator(pool.clone()).migrate().await.unwrap();
    let (actor_a, product_a) = bootstrap(&pool, "食品租户 A").await;
    let (actor_b, _) = bootstrap(&pool, "食品租户 B").await;
    let repositories = Arc::new(PgRepositories::new(pool.clone()));
    let writer: Arc<dyn FoundationWritePort> = Arc::new(PgFoundationWriter::new(pool.clone()));
    let service = FoundationService::new(repositories.foundation_repository(), writer);

    assert!(!service.food_extension_state(actor_a).await.unwrap().enabled);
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

    let saved = service
        .save_food_product_profile(actor_a, product_a, request(), "pg-food-00000001")
        .await
        .unwrap();
    let mut changed = request();
    changed.shelf_life_days = Some(999);
    let replayed = service
        .save_food_product_profile(actor_a, product_a, changed, "pg-food-00000001")
        .await
        .unwrap();
    assert_eq!(saved.id, replayed.id);
    assert_eq!(replayed.shelf_life_days, Some(180));

    let error = service
        .save_food_product_profile(actor_b, product_a, request(), "pg-food-00000002")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("不属于当前租户"));
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM food_product_profiles")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    pool.close().await;
}
