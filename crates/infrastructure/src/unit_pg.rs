#![cfg(feature = "postgres")]

use async_trait::async_trait;
use sqlx::{PgPool, Row};

use jxc_domain::*;

use crate::error::database_to_domain;

pub struct PgUnitRepository {
    pool: PgPool,
}

impl PgUnitRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl UnitRepository for PgUnitRepository {
    async fn create(&self, unit: &Unit) -> Result<(), DomainError> {
        sqlx::query("INSERT INTO units (id,tenant_id,code,name,active) VALUES ($1,$2,$3,$4,$5)")
            .bind(unit.id.as_uuid())
            .bind(unit.tenant_id.as_uuid())
            .bind(&unit.code)
            .bind(&unit.name)
            .bind(unit.active)
            .execute(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(())
    }

    async fn find(&self, tenant_id: TenantId, id: UnitId) -> Result<Option<Unit>, DomainError> {
        let row = sqlx::query(
            "SELECT id,tenant_id,code,name,active FROM units WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(|row| map_unit(&row)).transpose()
    }

    async fn list(&self, tenant_id: TenantId) -> Result<Vec<Unit>, DomainError> {
        let rows = sqlx::query(
            "SELECT id,tenant_id,code,name,active FROM units WHERE tenant_id=$1 ORDER BY name",
        )
        .bind(tenant_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;
        rows.iter().map(map_unit).collect()
    }
}

fn map_unit(row: &sqlx::postgres::PgRow) -> Result<Unit, DomainError> {
    Ok(Unit {
        id: row
            .try_get::<uuid::Uuid, _>("id")
            .map_err(database_to_domain)?
            .into(),
        tenant_id: row
            .try_get::<uuid::Uuid, _>("tenant_id")
            .map_err(database_to_domain)?
            .into(),
        code: row.try_get("code").map_err(database_to_domain)?,
        name: row.try_get("name").map_err(database_to_domain)?,
        active: row.try_get("active").map_err(database_to_domain)?,
    })
}
