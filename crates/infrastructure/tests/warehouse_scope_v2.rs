#![cfg(feature = "sqlite")]

use jxc_application::Migrator;
use jxc_domain::*;
use jxc_infrastructure::{SqliteMigrator, SqliteWarehouseScopeRepository};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn fixture() -> (sqlx::SqlitePool, TenantId, UserId, WarehouseId, WarehouseId) {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    SqliteMigrator(pool.clone()).migrate().await.unwrap();
    let tenant = TenantId::new();
    let user = UserId::new();
    sqlx::query("INSERT INTO tenants (id,name) VALUES (?1,'授权测试')")
        .bind(tenant.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (id,tenant_id,username,password_hash,display_name,role,active) \
         VALUES (?1,?2,'u','unused','用户','warehouse',1)",
    )
    .bind(user.to_string())
    .bind(tenant.to_string())
    .execute(&pool)
    .await
    .unwrap();

    let first = Warehouse::new(tenant, "W1".into(), "一号仓".into(), None).unwrap();
    let second = Warehouse::new(tenant, "W2".into(), "二号仓".into(), None).unwrap();
    for warehouse in [&first, &second] {
        sqlx::query("INSERT INTO warehouses (id,tenant_id,code,name) VALUES (?1,?2,?3,?4)")
            .bind(warehouse.id.to_string())
            .bind(tenant.to_string())
            .bind(&warehouse.code)
            .bind(&warehouse.name)
            .execute(&pool)
            .await
            .unwrap();
    }
    (pool, tenant, user, first.id, second.id)
}

fn grant(
    tenant: TenantId,
    subject_type: WarehouseSubjectType,
    subject_id: String,
    warehouse_id: WarehouseId,
    can_read: bool,
    can_write: bool,
) -> WarehouseGrant {
    WarehouseGrant {
        id: WarehouseScopeId::new(),
        tenant_id: tenant,
        subject_type,
        subject_id,
        warehouse_id,
        can_read,
        can_write,
    }
}

#[tokio::test]
async fn direct_and_role_grants_use_union_and_write_implies_read() {
    let (pool, tenant, user, first, second) = fixture().await;
    let repository = SqliteWarehouseScopeRepository::new(pool);
    let initial = repository
        .effective_access(tenant, user, Role::Warehouse)
        .await
        .unwrap();
    assert!(initial.is_empty(), "普通用户默认无仓库权限");

    repository
        .upsert_grant(&grant(
            tenant,
            WarehouseSubjectType::User,
            user.to_string(),
            first,
            true,
            false,
        ))
        .await
        .unwrap();
    repository
        .upsert_grant(&grant(
            tenant,
            WarehouseSubjectType::Role,
            Role::Warehouse.as_str().into(),
            first,
            false,
            true,
        ))
        .await
        .unwrap();
    repository
        .upsert_grant(&grant(
            tenant,
            WarehouseSubjectType::User,
            user.to_string(),
            second,
            true,
            false,
        ))
        .await
        .unwrap();

    let access = repository
        .effective_access(tenant, user, Role::Warehouse)
        .await
        .unwrap();
    assert_eq!(access.len(), 2);
    let first_access = access
        .iter()
        .find(|item| item.warehouse_id == first)
        .unwrap();
    assert!(first_access.can_read && first_access.can_write && first_access.effective_read());
    let second_access = access
        .iter()
        .find(|item| item.warehouse_id == second)
        .unwrap();
    assert!(second_access.can_read && !second_access.can_write);

    let admin = repository
        .effective_access(tenant, user, Role::Admin)
        .await
        .unwrap();
    assert_eq!(admin.len(), 2);
    assert!(admin.iter().all(|item| item.can_read && item.can_write));
}
