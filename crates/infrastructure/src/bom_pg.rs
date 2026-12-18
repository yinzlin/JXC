#![cfg(feature = "postgres")]

use async_trait::async_trait;
use chrono::Utc;
use sqlx::{PgPool, Row};

use jxc_domain::*;

use crate::error::InfraError;

pub struct PgBomRepository {
    pool: PgPool,
}

impl PgBomRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn map_bom(row: &sqlx::postgres::PgRow) -> Result<Bom, InfraError> {
    Ok(Bom {
        id: row.try_get::<uuid::Uuid, _>("id")?.into(),
        tenant_id: row.try_get::<uuid::Uuid, _>("tenant_id")?.into(),
        goods_id: row.try_get::<uuid::Uuid, _>("goods_id")?.into(),
        version: row.try_get("version")?,
        is_default: row.try_get("is_default")?,
        is_enabled: row.try_get("is_enabled")?,
        effective_from: row.try_get("effective_from")?,
        effective_to: row.try_get("effective_to")?,
        remark: row.try_get("remark")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_item(row: &sqlx::postgres::PgRow) -> Result<BomItem, InfraError> {
    Ok(BomItem {
        id: row.try_get::<uuid::Uuid, _>("id")?.into(),
        tenant_id: row.try_get::<uuid::Uuid, _>("tenant_id")?.into(),
        bom_id: row.try_get::<uuid::Uuid, _>("bom_id")?.into(),
        material_goods_id: row.try_get::<uuid::Uuid, _>("material_goods_id")?.into(),
        quantity: row.try_get("quantity")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

#[async_trait]
impl BomRepository for PgBomRepository {
    async fn create(&self, bom: &Bom) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO bom (id,tenant_id,goods_id,version,is_default,is_enabled, \
             effective_from,effective_to,remark,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
        )
        .bind(bom.id.as_uuid())
        .bind(bom.tenant_id.as_uuid())
        .bind(bom.goods_id.as_uuid())
        .bind(&bom.version)
        .bind(bom.is_default)
        .bind(bom.is_enabled)
        .bind(bom.effective_from)
        .bind(bom.effective_to)
        .bind(&bom.remark)
        .bind(bom.created_at)
        .bind(bom.updated_at)
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn update(&self, bom: &Bom) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE bom SET version=$3,is_default=$4,is_enabled=$5,effective_from=$6, \
             effective_to=$7,remark=$8,updated_at=$9 WHERE tenant_id=$1 AND id=$2",
        )
        .bind(bom.tenant_id.as_uuid())
        .bind(bom.id.as_uuid())
        .bind(&bom.version)
        .bind(bom.is_default)
        .bind(bom.is_enabled)
        .bind(bom.effective_from)
        .bind(bom.effective_to)
        .bind(&bom.remark)
        .bind(bom.updated_at)
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn delete(&self, tenant_id: TenantId, id: BomId) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        sqlx::query("DELETE FROM bom_item WHERE tenant_id=$1 AND bom_id=$2")
            .bind(tenant_id.as_uuid())
            .bind(id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        sqlx::query("DELETE FROM bom WHERE tenant_id=$1 AND id=$2")
            .bind(tenant_id.as_uuid())
            .bind(id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn find(&self, tenant_id: TenantId, id: BomId) -> Result<Option<Bom>, DomainError> {
        let row = sqlx::query(
            "SELECT id,tenant_id,goods_id,version,is_default,is_enabled,effective_from, \
             effective_to,remark,created_at,updated_at FROM bom WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        row.map(|row| map_bom(&row)).transpose().map_err(Into::into)
    }

    async fn find_version(
        &self,
        tenant_id: TenantId,
        goods_id: GoodsId,
        version: &str,
    ) -> Result<Option<Bom>, DomainError> {
        let row = sqlx::query(
            "SELECT id,tenant_id,goods_id,version,is_default,is_enabled,effective_from, \
             effective_to,remark,created_at,updated_at \
             FROM bom WHERE tenant_id=$1 AND goods_id=$2 AND version=$3",
        )
        .bind(tenant_id.as_uuid())
        .bind(goods_id.as_uuid())
        .bind(version)
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        row.map(|row| map_bom(&row)).transpose().map_err(Into::into)
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        goods_id: Option<GoodsId>,
        enabled: Option<bool>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<Bom>, DomainError> {
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM bom WHERE tenant_id=$1 \
             AND ($2::uuid IS NULL OR goods_id=$2) \
             AND ($3::boolean IS NULL OR is_enabled=$3)",
        )
        .bind(tenant_id.as_uuid())
        .bind(goods_id.map(|id| id.as_uuid()))
        .bind(enabled)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let rows = sqlx::query(
            "SELECT id,tenant_id,goods_id,version,is_default,is_enabled,effective_from, \
             effective_to,remark,created_at,updated_at \
             FROM bom WHERE tenant_id=$1 AND ($2::uuid IS NULL OR goods_id=$2) \
             AND ($3::boolean IS NULL OR is_enabled=$3) \
             ORDER BY goods_id,effective_from DESC,version LIMIT $4 OFFSET $5",
        )
        .bind(tenant_id.as_uuid())
        .bind(goods_id.map(|id| id.as_uuid()))
        .bind(enabled)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(Page {
            items: rows.iter().map(map_bom).collect::<Result<_, _>>()?,
            total,
        })
    }

    async fn clear_default(
        &self,
        tenant_id: TenantId,
        goods_id: GoodsId,
        except_id: Option<BomId>,
    ) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE bom SET is_default=FALSE, updated_at=$4 \
             WHERE tenant_id=$1 AND goods_id=$2 AND is_default=TRUE \
             AND ($3::uuid IS NULL OR id<>$3)",
        )
        .bind(tenant_id.as_uuid())
        .bind(goods_id.as_uuid())
        .bind(except_id.map(|id| id.as_uuid()))
        .bind(Utc::now())
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn add_item(&self, item: &BomItem) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO bom_item (id,tenant_id,bom_id,material_goods_id,quantity,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(item.id.as_uuid())
        .bind(item.tenant_id.as_uuid())
        .bind(item.bom_id.as_uuid())
        .bind(item.material_goods_id.as_uuid())
        .bind(item.quantity)
        .bind(item.created_at)
        .bind(item.updated_at)
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn delete_item(&self, tenant_id: TenantId, id: BomItemId) -> Result<(), DomainError> {
        sqlx::query("DELETE FROM bom_item WHERE tenant_id=$1 AND id=$2")
            .bind(tenant_id.as_uuid())
            .bind(id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(InfraError::from)?;
        Ok(())
    }

    async fn list_items(
        &self,
        tenant_id: TenantId,
        bom_id: BomId,
    ) -> Result<Vec<BomItem>, DomainError> {
        let rows = sqlx::query(
            "SELECT id,tenant_id,bom_id,material_goods_id,quantity,created_at,updated_at \
             FROM bom_item WHERE tenant_id=$1 AND bom_id=$2 ORDER BY material_goods_id",
        )
        .bind(tenant_id.as_uuid())
        .bind(bom_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.iter()
            .map(map_item)
            .collect::<Result<_, _>>()
            .map_err(Into::into)
    }
}
