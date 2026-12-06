#![cfg(feature = "postgres")]

use async_trait::async_trait;
use sqlx::{PgPool, Row};

use jxc_domain::*;

use crate::error::database_to_domain;

pub struct PgWarehouseScopeRepository {
    pool: PgPool,
}

impl PgWarehouseScopeRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl WarehouseScopeRepository for PgWarehouseScopeRepository {
    async fn effective_access(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        role: Role,
    ) -> Result<Vec<WarehouseAccess>, DomainError> {
        if role == Role::Admin {
            let rows = sqlx::query(
                "SELECT id FROM warehouses WHERE tenant_id=$1 AND active=TRUE ORDER BY id",
            )
            .bind(tenant_id.as_uuid())
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
            return rows
                .iter()
                .map(|row| {
                    let id: uuid::Uuid = row.try_get("id").map_err(database_to_domain)?;
                    Ok(WarehouseAccess {
                        warehouse_id: id.into(),
                        can_read: true,
                        can_write: true,
                    })
                })
                .collect();
        }

        let rows = sqlx::query(
            r#"SELECT warehouse_id, BOOL_OR(can_read) AS can_read,
                      BOOL_OR(can_write) AS can_write
               FROM warehouse_scope
               WHERE tenant_id=$1
                 AND ((subject_type='user' AND subject_id=$2)
                   OR (subject_type='role' AND subject_id=$3))
               GROUP BY warehouse_id
               ORDER BY warehouse_id"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(user_id.as_uuid().to_string())
        .bind(role.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;

        rows.iter()
            .map(|row| {
                let warehouse_id: uuid::Uuid =
                    row.try_get("warehouse_id").map_err(database_to_domain)?;
                let can_read: bool = row.try_get("can_read").map_err(database_to_domain)?;
                let can_write: bool = row.try_get("can_write").map_err(database_to_domain)?;
                Ok(WarehouseAccess {
                    warehouse_id: warehouse_id.into(),
                    can_read: can_read || can_write,
                    can_write,
                })
            })
            .collect()
    }

    async fn upsert_grant(&self, grant: &WarehouseGrant) -> Result<(), DomainError> {
        if grant.subject_id.trim().is_empty() {
            return Err(DomainError::validation("授权 subject_id 不能为空"));
        }
        sqlx::query(
            r#"INSERT INTO warehouse_scope
                (id,tenant_id,subject_type,subject_id,warehouse_id,can_read,can_write,created_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,NOW())
               ON CONFLICT (tenant_id,subject_type,subject_id,warehouse_id)
               DO UPDATE SET can_read=EXCLUDED.can_read, can_write=EXCLUDED.can_write"#,
        )
        .bind(grant.id.as_uuid())
        .bind(grant.tenant_id.as_uuid())
        .bind(grant.subject_type.as_str())
        .bind(&grant.subject_id)
        .bind(grant.warehouse_id.as_uuid())
        .bind(grant.can_read)
        .bind(grant.can_write)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }
}
