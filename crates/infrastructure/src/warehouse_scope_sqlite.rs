#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use sqlx::{Row, SqlitePool};

use jxc_domain::*;

use crate::{error::InfraError, sqlite::support};

pub struct SqliteWarehouseScopeRepository {
    pool: SqlitePool,
}

impl SqliteWarehouseScopeRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    async fn warehouse_rows(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<(WarehouseId, String)>, DomainError> {
        let rows = sqlx::query("SELECT id, name FROM warehouses WHERE tenant_id=?1 AND active=1")
            .bind(tenant_id.to_string())
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        rows.iter()
            .map(|row| -> Result<(WarehouseId, String), InfraError> {
                let id: uuid::Uuid = support::text(row, "id")?
                    .parse()
                    .map_err(|error| InfraError::message(format!("无效仓库 ID: {error}")))?;
                Ok((WarehouseId::from(id), support::text(row, "name")?))
            })
            .map(|result| result.map_err(DomainError::from))
            .collect()
    }
}

#[async_trait]
impl WarehouseScopeRepository for SqliteWarehouseScopeRepository {
    async fn effective_access(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        role: Role,
    ) -> Result<Vec<WarehouseAccess>, DomainError> {
        if role == Role::Admin {
            return Ok(self
                .warehouse_rows(tenant_id)
                .await?
                .into_iter()
                .map(|(warehouse_id, _)| WarehouseAccess {
                    warehouse_id,
                    can_read: true,
                    can_write: true,
                })
                .collect());
        }

        let rows = sqlx::query(
            r#"SELECT warehouse_id, MAX(can_read) AS can_read, MAX(can_write) AS can_write
               FROM warehouse_scope
               WHERE tenant_id=?1
                 AND ((subject_type='user' AND subject_id=?2)
                   OR (subject_type='role' AND subject_id=?3))
               GROUP BY warehouse_id
               ORDER BY warehouse_id"#,
        )
        .bind(tenant_id.to_string())
        .bind(user_id.to_string())
        .bind(role.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;

        rows.iter()
            .map(|row| -> Result<WarehouseAccess, InfraError> {
                let id: String = row.try_get("warehouse_id")?;
                let uuid = id
                    .parse::<uuid::Uuid>()
                    .map_err(|error| InfraError::message(error.to_string()))?;
                let can_read: i64 = row.try_get("can_read")?;
                let can_write: i64 = row.try_get("can_write")?;
                Ok(WarehouseAccess {
                    warehouse_id: WarehouseId::from(uuid),
                    can_read: can_read != 0 || can_write != 0,
                    can_write: can_write != 0,
                })
            })
            .map(|result| result.map_err(DomainError::from))
            .collect()
    }

    async fn upsert_grant(&self, grant: &WarehouseGrant) -> Result<(), DomainError> {
        // A role write grant may be combined with a direct user read grant.
        // The effective union normalizes write to imply read; per-record
        // can_read remains independent so those grants can be audited.
        sqlx::query(
            r#"INSERT INTO warehouse_scope
                (id,tenant_id,subject_type,subject_id,warehouse_id,can_read,can_write,created_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
               ON CONFLICT (tenant_id,subject_type,subject_id,warehouse_id)
               DO UPDATE SET can_read=excluded.can_read, can_write=excluded.can_write"#,
        )
        .bind(grant.id.to_string())
        .bind(grant.tenant_id.to_string())
        .bind(grant.subject_type.as_str())
        .bind(&grant.subject_id)
        .bind(grant.warehouse_id.to_string())
        .bind(i64::from(grant.can_read))
        .bind(i64::from(grant.can_write))
        .bind(support::timestamp(chrono::Utc::now()))
        .execute(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        Ok(())
    }
}
