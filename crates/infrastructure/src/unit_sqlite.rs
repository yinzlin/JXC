#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use sqlx::SqlitePool;

use jxc_domain::*;

use crate::{error::InfraError, sqlite::support};

pub struct SqliteUnitRepository {
    pool: SqlitePool,
}

impl SqliteUnitRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl UnitRepository for SqliteUnitRepository {
    async fn create(&self, unit: &Unit) -> Result<(), DomainError> {
        if unit.name.trim().is_empty() || unit.name.chars().count() > 100 {
            return Err(DomainError::validation("单位名称长度必须为 1-100 个字符"));
        }
        sqlx::query("INSERT INTO units (id,tenant_id,code,name,active) VALUES (?1,?2,?3,?4,?5)")
            .bind(unit.id.to_string())
            .bind(unit.tenant_id.to_string())
            .bind(&unit.code)
            .bind(&unit.name)
            .bind(i64::from(unit.active))
            .execute(&self.pool)
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        Ok(())
    }

    async fn find(&self, tenant_id: TenantId, id: UnitId) -> Result<Option<Unit>, DomainError> {
        let row = sqlx::query("SELECT * FROM units WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(InfraError::from)?;
        row.map(|row| map_unit(&row)).transpose()
    }

    async fn list(&self, tenant_id: TenantId) -> Result<Vec<Unit>, DomainError> {
        let rows = sqlx::query("SELECT * FROM units WHERE tenant_id=?1 ORDER BY name")
            .bind(tenant_id.to_string())
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        rows.iter().map(map_unit).collect()
    }
}

fn map_unit(row: &sqlx::sqlite::SqliteRow) -> Result<Unit, DomainError> {
    let id = support::text(row, "id")?
        .parse::<uuid::Uuid>()
        .map_err(|error| InfraError::message(error.to_string()))?;
    let tenant_id = support::text(row, "tenant_id")?
        .parse::<uuid::Uuid>()
        .map_err(|error| InfraError::message(error.to_string()))?;
    Ok(Unit {
        id: UnitId::from(id),
        tenant_id: TenantId::from(tenant_id),
        code: support::optional_text(row, "code")?,
        name: support::text(row, "name")?,
        active: support::boolean(row, "active")?,
    })
}
