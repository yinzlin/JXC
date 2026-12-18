#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use chrono::Utc;
use sqlx::SqlitePool;

use jxc_domain::*;

use crate::{error::InfraError, sqlite::support};

pub struct SqliteBomRepository {
    pool: SqlitePool,
}

impl SqliteBomRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

fn map_bom(row: &sqlx::sqlite::SqliteRow) -> Result<Bom, InfraError> {
    Ok(Bom {
        id: support::uuid(row, "id")?.into(),
        tenant_id: support::uuid(row, "tenant_id")?.into(),
        goods_id: support::uuid(row, "goods_id")?.into(),
        version: support::text(row, "version")?,
        is_default: support::boolean(row, "is_default")?,
        is_enabled: support::boolean(row, "is_enabled")?,
        effective_from: support::datetime(row, "effective_from")?,
        effective_to: support::optional_datetime(row, "effective_to")?,
        remark: support::optional_text(row, "remark")?,
        created_at: support::datetime(row, "created_at")?,
        updated_at: support::datetime(row, "updated_at")?,
    })
}

fn map_item(row: &sqlx::sqlite::SqliteRow) -> Result<BomItem, InfraError> {
    Ok(BomItem {
        id: support::uuid(row, "id")?.into(),
        tenant_id: support::uuid(row, "tenant_id")?.into(),
        bom_id: support::uuid(row, "bom_id")?.into(),
        material_goods_id: support::uuid(row, "material_goods_id")?.into(),
        quantity: support::decimal(row, "quantity")?,
        created_at: support::datetime(row, "created_at")?,
        updated_at: support::datetime(row, "updated_at")?,
    })
}

#[async_trait]
impl BomRepository for SqliteBomRepository {
    async fn create(&self, bom: &Bom) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO bom (id,tenant_id,goods_id,version,is_default,is_enabled, \
             effective_from,effective_to,remark,created_at,updated_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        )
        .bind(bom.id.as_uuid().to_string())
        .bind(bom.tenant_id.as_uuid().to_string())
        .bind(bom.goods_id.as_uuid().to_string())
        .bind(&bom.version)
        .bind(i64::from(bom.is_default))
        .bind(i64::from(bom.is_enabled))
        .bind(support::timestamp(bom.effective_from))
        .bind(bom.effective_to.map(support::timestamp))
        .bind(&bom.remark)
        .bind(support::timestamp(bom.created_at))
        .bind(support::timestamp(bom.updated_at))
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn update(&self, bom: &Bom) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE bom SET version=?3,is_default=?4,is_enabled=?5,effective_from=?6, \
             effective_to=?7,remark=?8,updated_at=?9 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(bom.tenant_id.as_uuid().to_string())
        .bind(bom.id.as_uuid().to_string())
        .bind(&bom.version)
        .bind(i64::from(bom.is_default))
        .bind(i64::from(bom.is_enabled))
        .bind(support::timestamp(bom.effective_from))
        .bind(bom.effective_to.map(support::timestamp))
        .bind(&bom.remark)
        .bind(support::timestamp(bom.updated_at))
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn delete(&self, tenant_id: TenantId, id: BomId) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        sqlx::query("DELETE FROM bom_item WHERE tenant_id=?1 AND bom_id=?2")
            .bind(tenant_id.as_uuid().to_string())
            .bind(id.as_uuid().to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        sqlx::query("DELETE FROM bom WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.as_uuid().to_string())
            .bind(id.as_uuid().to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn find(&self, tenant_id: TenantId, id: BomId) -> Result<Option<Bom>, DomainError> {
        let row = sqlx::query(
            "SELECT id,tenant_id,goods_id,version,is_default,is_enabled,effective_from, \
             effective_to,remark,created_at,updated_at FROM bom WHERE tenant_id=?1 AND id=?2",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(id.as_uuid().to_string())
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
             FROM bom WHERE tenant_id=?1 AND goods_id=?2 AND version=?3",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(goods_id.as_uuid().to_string())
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
        let goods_id = goods_id.map(|id| id.as_uuid().to_string());
        let enabled = enabled.map(i64::from);
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM bom WHERE tenant_id=?1 \
             AND (?2 IS NULL OR goods_id=?2) AND (?3 IS NULL OR is_enabled=?3)",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(&goods_id)
        .bind(enabled)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let rows = sqlx::query(
            "SELECT id,tenant_id,goods_id,version,is_default,is_enabled,effective_from, \
             effective_to,remark,created_at,updated_at \
             FROM bom WHERE tenant_id=?1 AND (?2 IS NULL OR goods_id=?2) \
             AND (?3 IS NULL OR is_enabled=?3) \
             ORDER BY goods_id,effective_from DESC,version LIMIT ?4 OFFSET ?5",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(&goods_id)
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
        let except_id = except_id.map(|id| id.as_uuid().to_string());
        sqlx::query(
            "UPDATE bom SET is_default=0, updated_at=?4 \
             WHERE tenant_id=?1 AND goods_id=?2 AND is_default=1 \
             AND (?3 IS NULL OR id<>?3)",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(goods_id.as_uuid().to_string())
        .bind(&except_id)
        .bind(support::timestamp(Utc::now()))
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn add_item(&self, item: &BomItem) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO bom_item (id,tenant_id,bom_id,material_goods_id,quantity,created_at,updated_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
        )
        .bind(item.id.as_uuid().to_string())
        .bind(item.tenant_id.as_uuid().to_string())
        .bind(item.bom_id.as_uuid().to_string())
        .bind(item.material_goods_id.as_uuid().to_string())
        .bind(item.quantity.to_string())
        .bind(support::timestamp(item.created_at))
        .bind(support::timestamp(item.updated_at))
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn delete_item(&self, tenant_id: TenantId, id: BomItemId) -> Result<(), DomainError> {
        sqlx::query("DELETE FROM bom_item WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.as_uuid().to_string())
            .bind(id.as_uuid().to_string())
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
             FROM bom_item WHERE tenant_id=?1 AND bom_id=?2 ORDER BY material_goods_id",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(bom_id.as_uuid().to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.iter()
            .map(map_item)
            .collect::<Result<_, _>>()
            .map_err(Into::into)
    }
}
