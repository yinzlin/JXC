#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use sqlx::{Row, SqlitePool};

use jxc_application::{goods_response_json, goods_with_sku_response_json, sku_response_json};
use jxc_domain::*;

use crate::{
    error::InfraError,
    sqlite::{support, write::reserve_idempotency},
};

pub struct SqliteGoodsRepository {
    pool: SqlitePool,
}

impl SqliteGoodsRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl GoodsRepository for SqliteGoodsRepository {
    async fn create_goods(&self, goods: &Goods) -> Result<(), DomainError> {
        goods.validate()?;
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        insert_goods_sqlite(&mut tx, goods).await?;
        tx.commit()
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        Ok(())
    }

    async fn create_goods_idempotent(
        &self,
        goods: &Goods,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<Goods>, DomainError> {
        goods.validate()?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(domain_db_error)?;
        let reference = goods.goods_code.clone();
        let inserted = reserve_goods_key(
            &mut tx,
            goods.tenant_id,
            idempotency_key,
            "goods.create",
            "goods",
            &reference,
        )
        .await?;
        if !inserted {
            let response =
                idempotency_response_sqlite(&mut tx, goods.tenant_id, idempotency_key).await?;
            let existing = find_goods_tx(&mut tx, goods.tenant_id, &goods.goods_code).await?;
            tx.commit().await.map_err(domain_db_error)?;
            return Ok(IdempotentGoodsWrite {
                value: existing.ok_or_else(|| {
                    DomainError::conflict("幂等键对应的首次物料已不存在，请使用新的幂等键")
                })?,
                replayed: true,
                response_json: Some(response),
            });
        }
        insert_goods_sqlite(&mut tx, goods).await?;
        let response_json = goods_response_json(goods).map_err(domain_app_error)?;
        save_idempotency_response_sqlite(&mut tx, goods.tenant_id, idempotency_key, &response_json)
            .await?;
        tx.commit().await.map_err(domain_db_error)?;
        Ok(IdempotentGoodsWrite {
            value: goods.clone(),
            replayed: false,
            response_json: None,
        })
    }

    async fn update_goods(&self, goods: &Goods) -> Result<(), DomainError> {
        goods.validate()?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        let previous_active: i64 =
            sqlx::query_scalar("SELECT active FROM goods WHERE tenant_id=?1 AND id=?2")
                .bind(goods.tenant_id.to_string())
                .bind(goods.id.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(|error| DomainError::from(InfraError::from(error)))?
                .ok_or_else(|| DomainError::not_found("物料不存在"))?;
        if previous_active != 0 && !goods.active {
            let impact = deactivation_impact_tx(
                &mut tx,
                goods.tenant_id,
                DeactivationTarget::Goods(goods.id),
            )
            .await?;
            ensure_deactivation_allowed(&impact)?;
        }
        update_goods_sqlite(&mut tx, goods).await?;
        tx.commit()
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        Ok(())
    }

    async fn update_goods_idempotent(
        &self,
        goods: &Goods,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<Goods>, DomainError> {
        goods.validate()?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(domain_db_error)?;
        let inserted = reserve_goods_key(
            &mut tx,
            goods.tenant_id,
            idempotency_key,
            "goods.update",
            "goods",
            &goods.id.to_string(),
        )
        .await?;
        if !inserted {
            let response =
                idempotency_response_sqlite(&mut tx, goods.tenant_id, idempotency_key).await?;
            let existing = find_goods_by_id_tx(&mut tx, goods.tenant_id, goods.id).await?;
            tx.commit().await.map_err(domain_db_error)?;
            return Ok(IdempotentGoodsWrite {
                value: existing.ok_or_else(|| DomainError::not_found("物料不存在"))?,
                replayed: true,
                response_json: Some(response),
            });
        }
        let previous_active: i64 =
            sqlx::query_scalar("SELECT active FROM goods WHERE tenant_id=?1 AND id=?2")
                .bind(goods.tenant_id.to_string())
                .bind(goods.id.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(domain_db_error)?
                .ok_or_else(|| DomainError::not_found("物料不存在"))?;
        if previous_active != 0 && !goods.active {
            let impact = deactivation_impact_tx(
                &mut tx,
                goods.tenant_id,
                DeactivationTarget::Goods(goods.id),
            )
            .await?;
            ensure_deactivation_allowed(&impact)?;
        }
        update_goods_sqlite(&mut tx, goods).await?;
        let response_json = goods_response_json(goods).map_err(domain_app_error)?;
        save_idempotency_response_sqlite(&mut tx, goods.tenant_id, idempotency_key, &response_json)
            .await?;
        tx.commit().await.map_err(domain_db_error)?;
        Ok(IdempotentGoodsWrite {
            value: goods.clone(),
            replayed: false,
            response_json: None,
        })
    }

    async fn find_goods(
        &self,
        tenant_id: TenantId,
        id: GoodsId,
    ) -> Result<Option<Goods>, DomainError> {
        let row = sqlx::query(
            "SELECT g.*, u.name AS base_unit_name FROM goods g \
             LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
             WHERE g.tenant_id=?1 AND g.id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        row.map(|row| map_goods(&row)).transpose()
    }

    async fn find_goods_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<Goods>, DomainError> {
        let row = sqlx::query(
            "SELECT g.*, u.name AS base_unit_name FROM goods g \
             LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
             WHERE g.tenant_id=?1 AND g.goods_code=?2",
        )
        .bind(tenant_id.to_string())
        .bind(code.trim().to_uppercase())
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        row.map(|row| map_goods(&row)).transpose()
    }

    async fn create_sku(&self, sku: &Sku) -> Result<(), DomainError> {
        sku.validate()?;
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        insert_sku_sqlite(&mut tx, sku).await?;
        tx.commit()
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        Ok(())
    }

    async fn create_sku_idempotent(
        &self,
        sku: &Sku,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<Sku>, DomainError> {
        sku.validate()?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(domain_db_error)?;
        let inserted = reserve_goods_key(
            &mut tx,
            sku.tenant_id,
            idempotency_key,
            "sku.create",
            "sku",
            &sku.sku_code,
        )
        .await?;
        if !inserted {
            let response =
                idempotency_response_sqlite(&mut tx, sku.tenant_id, idempotency_key).await?;
            let existing = find_sku_by_code_tx(&mut tx, sku.tenant_id, &sku.sku_code).await?;
            tx.commit().await.map_err(domain_db_error)?;
            return Ok(IdempotentGoodsWrite {
                value: existing.ok_or_else(|| {
                    DomainError::conflict("幂等键对应的首次 SKU 已不存在，请使用新的幂等键")
                })?,
                replayed: true,
                response_json: Some(response),
            });
        }
        insert_sku_sqlite(&mut tx, sku).await?;
        let response_json = sku_response_json(sku).map_err(domain_app_error)?;
        save_idempotency_response_sqlite(&mut tx, sku.tenant_id, idempotency_key, &response_json)
            .await?;
        tx.commit().await.map_err(domain_db_error)?;
        Ok(IdempotentGoodsWrite {
            value: sku.clone(),
            replayed: false,
            response_json: None,
        })
    }

    async fn update_sku(&self, sku: &Sku) -> Result<(), DomainError> {
        sku.validate()?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        let previous_active: i64 =
            sqlx::query_scalar("SELECT is_enabled FROM skus WHERE tenant_id=?1 AND id=?2")
                .bind(sku.tenant_id.to_string())
                .bind(sku.id.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(|error| DomainError::from(InfraError::from(error)))?
                .ok_or_else(|| DomainError::not_found("SKU 不存在"))?;
        if previous_active != 0 && !sku.active {
            let impact =
                deactivation_impact_tx(&mut tx, sku.tenant_id, DeactivationTarget::Sku(sku.id))
                    .await?;
            ensure_deactivation_allowed(&impact)?;
        }
        update_sku_sqlite(&mut tx, sku).await?;
        tx.commit()
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        Ok(())
    }

    async fn update_sku_idempotent(
        &self,
        sku: &Sku,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<Sku>, DomainError> {
        sku.validate()?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(domain_db_error)?;
        let inserted = reserve_goods_key(
            &mut tx,
            sku.tenant_id,
            idempotency_key,
            "sku.update",
            "sku",
            &sku.id.to_string(),
        )
        .await?;
        if !inserted {
            let response =
                idempotency_response_sqlite(&mut tx, sku.tenant_id, idempotency_key).await?;
            let existing = find_sku_by_id_tx(&mut tx, sku.tenant_id, sku.id).await?;
            tx.commit().await.map_err(domain_db_error)?;
            return Ok(IdempotentGoodsWrite {
                value: existing.ok_or_else(|| DomainError::not_found("SKU 不存在"))?,
                replayed: true,
                response_json: Some(response),
            });
        }
        let previous_active: i64 =
            sqlx::query_scalar("SELECT is_enabled FROM skus WHERE tenant_id=?1 AND id=?2")
                .bind(sku.tenant_id.to_string())
                .bind(sku.id.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(domain_db_error)?
                .ok_or_else(|| DomainError::not_found("SKU 不存在"))?;
        if previous_active != 0 && !sku.active {
            let impact =
                deactivation_impact_tx(&mut tx, sku.tenant_id, DeactivationTarget::Sku(sku.id))
                    .await?;
            ensure_deactivation_allowed(&impact)?;
        }
        update_sku_sqlite(&mut tx, sku).await?;
        let response_json = sku_response_json(sku).map_err(domain_app_error)?;
        save_idempotency_response_sqlite(&mut tx, sku.tenant_id, idempotency_key, &response_json)
            .await?;
        tx.commit().await.map_err(domain_db_error)?;
        Ok(IdempotentGoodsWrite {
            value: sku.clone(),
            replayed: false,
            response_json: None,
        })
    }

    async fn find_sku(&self, tenant_id: TenantId, id: SkuId) -> Result<Option<Sku>, DomainError> {
        let row = sqlx::query(
            "SELECT s.*, u.name AS unit_name FROM skus s \
             LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
             WHERE s.tenant_id=?1 AND s.id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        row.map(|row| map_sku(&row)).transpose()
    }

    async fn find_sku_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<Sku>, DomainError> {
        let row = sqlx::query(
            "SELECT s.*, u.name AS unit_name FROM skus s \
             LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
             WHERE s.tenant_id=?1 AND s.sku_code=?2",
        )
        .bind(tenant_id.to_string())
        .bind(code.trim().to_uppercase())
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        row.map(|row| map_sku(&row)).transpose()
    }

    async fn list_skus(
        &self,
        tenant_id: TenantId,
        goods_id: Option<GoodsId>,
    ) -> Result<Vec<Sku>, DomainError> {
        let rows = if let Some(goods_id) = goods_id {
            sqlx::query(
                "SELECT s.*, u.name AS unit_name FROM skus s \
                 LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
                 WHERE s.tenant_id=?1 AND s.goods_id=?2 ORDER BY s.sku_code",
            )
            .bind(tenant_id.to_string())
            .bind(goods_id.to_string())
            .fetch_all(&self.pool)
            .await
        } else {
            sqlx::query(
                "SELECT s.*, u.name AS unit_name FROM skus s \
                 LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
                 WHERE s.tenant_id=?1 ORDER BY s.sku_code",
            )
            .bind(tenant_id.to_string())
            .fetch_all(&self.pool)
            .await
        }
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        rows.iter().map(map_sku).collect()
    }

    async fn create_sku_unit(&self, unit: &SkuUnit) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO sku_units \
             (id,tenant_id,sku_id,name,factor_to_base,is_base,active,created_at,updated_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        )
        .bind(unit.id.to_string())
        .bind(unit.tenant_id.to_string())
        .bind(unit.sku_id.to_string())
        .bind(&unit.name)
        .bind(unit.factor_to_base.raw())
        .bind(i64::from(unit.is_base))
        .bind(i64::from(unit.active))
        .bind(support::timestamp(unit.created_at))
        .bind(support::timestamp(unit.updated_at))
        .execute(&self.pool)
        .await
        .map_err(map_write_error)?;
        Ok(())
    }

    async fn list_sku_units(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
    ) -> Result<Vec<SkuUnit>, DomainError> {
        let rows = sqlx::query(
            "SELECT * FROM sku_units WHERE tenant_id=?1 AND sku_id=?2 ORDER BY is_base DESC,name",
        )
        .bind(tenant_id.to_string())
        .bind(sku_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        rows.iter()
            .map(|row| {
                Ok(SkuUnit {
                    id: parse_id(&support::text(row, "id")?)?,
                    tenant_id: parse_id(&support::text(row, "tenant_id")?)?,
                    sku_id: parse_id(&support::text(row, "sku_id")?)?,
                    name: support::text(row, "name")?,
                    factor_to_base: Rate6::from_raw(support::integer(row, "factor_to_base")?),
                    is_base: support::boolean(row, "is_base")?,
                    active: support::boolean(row, "active")?,
                    created_at: support::datetime(row, "created_at")?,
                    updated_at: support::datetime(row, "updated_at")?,
                })
            })
            .collect()
    }

    async fn list_goods(&self, tenant_id: TenantId) -> Result<Vec<Goods>, DomainError> {
        let rows = sqlx::query(
            "SELECT g.*, u.name AS base_unit_name FROM goods g \
             LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
             WHERE g.tenant_id=?1 ORDER BY g.goods_code, g.id",
        )
        .bind(tenant_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        rows.iter().map(map_goods).collect()
    }

    async fn search_goods(
        &self,
        tenant_id: TenantId,
        keyword: &str,
        active: Option<bool>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<Goods>, i64), DomainError> {
        let keyword = keyword.trim().to_lowercase();
        let active = active.map(i64::from);
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM goods g WHERE g.tenant_id=?1 \
             AND (?2='' OR instr(lower(g.goods_code),?2)>0 OR instr(lower(g.name),?2)>0 OR instr(lower(COALESCE(g.spec_base,'')),?2)>0) \
             AND (?3 IS NULL OR g.active=?3)",
        )
        .bind(tenant_id.to_string())
        .bind(&keyword)
        .bind(active)
        .fetch_one(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        let rows = sqlx::query(
            "SELECT g.*, u.name AS base_unit_name FROM goods g \
             LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
             WHERE g.tenant_id=?1 \
             AND (?2='' OR instr(lower(g.goods_code),?2)>0 OR instr(lower(g.name),?2)>0 OR instr(lower(COALESCE(g.spec_base,'')),?2)>0) \
             AND (?3 IS NULL OR g.active=?3) \
             ORDER BY g.active DESC, g.goods_code LIMIT ?4 OFFSET ?5",
        )
        .bind(tenant_id.to_string())
        .bind(&keyword)
        .bind(active)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        Ok((
            rows.iter().map(map_goods).collect::<Result<Vec<_>, _>>()?,
            total,
        ))
    }

    async fn create_goods_with_default_sku(
        &self,
        goods: &Goods,
        sku: &Sku,
    ) -> Result<(), DomainError> {
        goods.validate()?;
        sku.validate()?;
        if sku.goods_id != goods.id || sku.tenant_id != goods.tenant_id {
            return Err(DomainError::validation("默认 SKU 必须属于同一物料和租户"));
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        insert_goods_sqlite(&mut tx, goods).await?;
        insert_sku_sqlite(&mut tx, sku).await?;
        tx.commit()
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        Ok(())
    }

    async fn create_goods_with_default_sku_idempotent(
        &self,
        goods: &Goods,
        sku: &Sku,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<(Goods, Sku)>, DomainError> {
        goods.validate()?;
        sku.validate()?;
        if sku.goods_id != goods.id || sku.tenant_id != goods.tenant_id {
            return Err(DomainError::validation("默认 SKU 必须属于同一物料和租户"));
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(domain_db_error)?;
        let inserted = reserve_goods_key(
            &mut tx,
            goods.tenant_id,
            idempotency_key,
            "goods.create_with_default_sku",
            "goods",
            &format!("{}|{}", goods.goods_code, sku.sku_code),
        )
        .await?;
        if !inserted {
            let response =
                idempotency_response_sqlite(&mut tx, goods.tenant_id, idempotency_key).await?;
            let existing_goods = find_goods_tx(&mut tx, goods.tenant_id, &goods.goods_code).await?;
            let existing_sku = find_sku_by_code_tx(&mut tx, goods.tenant_id, &sku.sku_code).await?;
            tx.commit().await.map_err(domain_db_error)?;
            let value = match (existing_goods, existing_sku) {
                (Some(goods), Some(sku)) if sku.goods_id == goods.id => (goods, sku),
                _ => {
                    return Err(DomainError::conflict(
                        "幂等键对应的首次物料或默认 SKU 已不存在，请使用新的幂等键",
                    ));
                }
            };
            return Ok(IdempotentGoodsWrite {
                value,
                replayed: true,
                response_json: Some(response),
            });
        }
        insert_goods_sqlite(&mut tx, goods).await?;
        insert_sku_sqlite(&mut tx, sku).await?;
        let response_json = goods_with_sku_response_json(goods, sku).map_err(domain_app_error)?;
        save_idempotency_response_sqlite(&mut tx, goods.tenant_id, idempotency_key, &response_json)
            .await?;
        tx.commit().await.map_err(domain_db_error)?;
        Ok(IdempotentGoodsWrite {
            value: (goods.clone(), sku.clone()),
            replayed: false,
            response_json: None,
        })
    }

    async fn deactivation_impact(
        &self,
        tenant_id: TenantId,
        target: DeactivationTarget,
    ) -> Result<DeactivationImpact, DomainError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        let impact = deactivation_impact_tx(&mut tx, tenant_id, target).await?;
        tx.commit()
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        Ok(impact)
    }

    async fn bind_product_sku(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
        sku_id: SkuId,
        created_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<ProductSkuBinding, DomainError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        let product_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM products WHERE tenant_id=?1 AND id=?2)",
        )
        .bind(tenant_id.to_string())
        .bind(product_id.to_string())
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        if !product_exists {
            return Err(DomainError::not_found("旧商品不存在"));
        }
        let sku_goods: Option<String> =
            sqlx::query_scalar("SELECT goods_id FROM skus WHERE tenant_id=?1 AND id=?2")
                .bind(tenant_id.to_string())
                .bind(sku_id.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(|error| DomainError::from(InfraError::from(error)))?;
        let Some(_) = sku_goods else {
            return Err(DomainError::not_found("SKU 不存在"));
        };
        // The legacy product and v2 goods are separate identities. Explicit
        // existence checks above preserve that bridge without inferring equality.
        sqlx::query(
            "INSERT INTO product_sku_bindings (tenant_id,product_id,sku_id,created_at) \
             VALUES (?1,?2,?3,?4) \
             ON CONFLICT(tenant_id,product_id) DO UPDATE SET \
               sku_id=excluded.sku_id,created_at=excluded.created_at",
        )
        .bind(tenant_id.to_string())
        .bind(product_id.to_string())
        .bind(sku_id.to_string())
        .bind(support::timestamp(created_at))
        .execute(&mut *tx)
        .await
        .map_err(map_write_error)?;
        backfill_product_links(&mut tx, tenant_id, product_id, sku_id).await?;
        tx.commit()
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        Ok(ProductSkuBinding {
            tenant_id,
            product_id,
            sku_id,
            created_at,
        })
    }

    async fn ensure_default_product_sku(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
        created_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<ProductSkuBinding, DomainError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        if let Some(existing) = load_binding(&mut tx, tenant_id, product_id).await? {
            tx.commit()
                .await
                .map_err(|error| DomainError::from(InfraError::from(error)))?;
            return Ok(existing);
        }
        let product = sqlx::query(
            "SELECT sku,name,specification,unit,category_id,image_url,purchase_allowed,sales_allowed,production_consumable,manufactured,track_inventory,allow_negative_stock FROM products WHERE tenant_id=?1 AND id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(product_id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?
        .ok_or_else(|| DomainError::not_found("旧商品不存在"))?;
        let code = support::text(&product, "sku")?;
        let name = support::text(&product, "name")?;
        let spec = support::optional_text(&product, "specification")?;
        let unit_name = support::text(&product, "unit")?;
        let category_id = optional_id(&product, "category_id")?;
        let image_url = support::optional_text(&product, "image_url")?
            .filter(|url| url.trim().len() <= 4_000_000);
        let flags = GoodsFlags {
            purchase_allowed: support::boolean(&product, "purchase_allowed")?,
            sales_allowed: support::boolean(&product, "sales_allowed")?,
            production_consumable: support::boolean(&product, "production_consumable")?,
            manufactured: support::boolean(&product, "manufactured")?,
            track_inventory: support::boolean(&product, "track_inventory")?,
            allow_negative_stock: support::boolean(&product, "allow_negative_stock")?,
            ..GoodsFlags::default()
        };
        let goods = Goods::new(
            tenant_id,
            code.clone(),
            name,
            spec,
            unit_name.clone(),
            category_id,
            flags,
        )?;
        let sku = Sku::new(
            tenant_id,
            goods.id,
            code,
            unit_name.clone(),
            Rate6::from_raw(1_000_000),
            None,
            None,
        )?;
        let unit_id: Option<String> = sqlx::query_scalar(
            "SELECT id FROM units WHERE tenant_id=?1 AND name=?2 ORDER BY CASE WHEN code IS NULL THEN 1 ELSE 0 END, id LIMIT 1",
        )
        .bind(tenant_id.to_string())
        .bind(&unit_name)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        let unit_id = match unit_id {
            Some(value) => parse_id::<UnitId>(&value)?,
            None => {
                let unit = Unit {
                    id: UnitId::new(),
                    tenant_id,
                    code: None,
                    name: unit_name,
                    active: true,
                };
                sqlx::query(
                    "INSERT INTO units (id,tenant_id,code,name,active) VALUES (?1,?2,NULL,?3,1)",
                )
                .bind(unit.id.to_string())
                .bind(tenant_id.to_string())
                .bind(&unit.name)
                .execute(&mut *tx)
                .await
                .map_err(map_write_error)?;
                unit.id
            }
        };
        sqlx::query(
            "INSERT INTO goods (id,tenant_id,category_id,goods_code,name,spec_base,image_url,base_unit_id,purchase_allowed,sales_allowed,production_consumable,manufactured,track_inventory,allow_negative_stock,created_at,updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        )
        .bind(goods.id.to_string())
        .bind(tenant_id.to_string())
        .bind(goods.category_id.map(|id| id.to_string()))
        .bind(&goods.goods_code)
        .bind(&goods.name)
        .bind(&goods.spec_base)
        .bind(image_url)
        .bind(unit_id.to_string())
        .bind(i64::from(goods.flags.purchase_allowed))
        .bind(i64::from(goods.flags.sales_allowed))
        .bind(i64::from(goods.flags.production_consumable))
        .bind(i64::from(goods.flags.manufactured))
        .bind(i64::from(goods.flags.track_inventory))
        .bind(i64::from(goods.flags.allow_negative_stock))
        .bind(support::timestamp(created_at))
        .bind(support::timestamp(created_at))
        .execute(&mut *tx)
        .await
        .map_err(map_write_error)?;
        sqlx::query(
            "INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate,is_enabled,created_at,updated_at) VALUES (?1,?2,?3,?4,?5,1000000,1,?6,?7)",
        )
        .bind(sku.id.to_string())
        .bind(tenant_id.to_string())
        .bind(goods.id.to_string())
        .bind(&sku.sku_code)
        .bind(unit_id.to_string())
        .bind(support::timestamp(created_at))
        .bind(support::timestamp(created_at))
        .execute(&mut *tx)
        .await
        .map_err(map_write_error)?;
        sqlx::query(
            "INSERT INTO sku_units (id,tenant_id,sku_id,name,factor_to_base,is_base,active,created_at,updated_at) VALUES (?1,?2,?3,?4,1000000,1,1,?5,?6)",
        )
        .bind(SkuUnitId::new().to_string())
        .bind(tenant_id.to_string())
        .bind(sku.id.to_string())
        .bind(&sku.unit_name)
        .bind(support::timestamp(created_at))
        .bind(support::timestamp(created_at))
        .execute(&mut *tx)
        .await
        .map_err(map_write_error)?;
        sqlx::query(
            "INSERT INTO product_sku_bindings (tenant_id,product_id,sku_id,created_at) VALUES (?1,?2,?3,?4)",
        )
        .bind(tenant_id.to_string())
        .bind(product_id.to_string())
        .bind(sku.id.to_string())
        .bind(support::timestamp(created_at))
        .execute(&mut *tx)
        .await
        .map_err(map_write_error)?;
        backfill_product_links(&mut tx, tenant_id, product_id, sku.id).await?;
        tx.commit()
            .await
            .map_err(|error| DomainError::from(InfraError::from(error)))?;
        Ok(ProductSkuBinding {
            tenant_id,
            product_id,
            sku_id: sku.id,
            created_at,
        })
    }

    async fn list_product_sku_bindings(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<ProductSkuBinding>, DomainError> {
        let rows = sqlx::query(
            "SELECT product_id,sku_id,created_at FROM product_sku_bindings \
             WHERE tenant_id=?1 ORDER BY product_id",
        )
        .bind(tenant_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(|error| DomainError::from(InfraError::from(error)))?;
        rows.iter()
            .map(|row| {
                Ok(ProductSkuBinding {
                    tenant_id,
                    product_id: parse_id(&support::text(row, "product_id")?)?,
                    sku_id: parse_id(&support::text(row, "sku_id")?)?,
                    created_at: support::datetime(row, "created_at")?,
                })
            })
            .collect()
    }
}

async fn load_binding(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    product_id: ProductId,
) -> Result<Option<ProductSkuBinding>, DomainError> {
    let row = sqlx::query(
        "SELECT sku_id,created_at FROM product_sku_bindings WHERE tenant_id=?1 AND product_id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(product_id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| DomainError::from(InfraError::from(error)))?;
    row.map(|row| {
        Ok(ProductSkuBinding {
            tenant_id,
            product_id,
            sku_id: parse_id(&support::text(&row, "sku_id")?)?,
            created_at: support::datetime(&row, "created_at")?,
        })
    })
    .transpose()
}

async fn backfill_product_links(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    product_id: ProductId,
    sku_id: SkuId,
) -> Result<(), DomainError> {
    for sql in [
        "UPDATE product_aliases SET goods_id=(SELECT s.goods_id FROM skus s WHERE s.tenant_id=product_aliases.tenant_id AND s.id=?3) WHERE tenant_id=?1 AND owner_id=?2 AND source='manual'",
        "UPDATE product_barcodes SET sku_id=?3 WHERE tenant_id=?1 AND product_id=?2",
        "UPDATE product_partner_links SET goods_id=(SELECT s.goods_id FROM skus s WHERE s.tenant_id=product_partner_links.tenant_id AND s.id=?3) WHERE tenant_id=?1 AND product_id=?2",
        "UPDATE product_scale_codes SET sku_id=?3 WHERE tenant_id=?1 AND product_id=?2",
        "UPDATE price_strategies SET sku_id=?3 WHERE tenant_id=?1 AND product_id=?2",
        "UPDATE goods SET image_url=(SELECT p.image_url FROM product_sku_bindings b JOIN products p ON p.tenant_id=b.tenant_id AND p.id=b.product_id WHERE b.tenant_id=goods.tenant_id AND b.sku_id=?3 AND p.image_url IS NOT NULL AND length(trim(p.image_url)) BETWEEN 1 AND 4000000 ORDER BY b.created_at,b.product_id LIMIT 1) WHERE tenant_id=?1 AND id=(SELECT goods_id FROM skus WHERE tenant_id=?1 AND id=?3) AND (image_url IS NULL OR length(trim(image_url))=0)",
    ] {
        sqlx::query(sql)
            .bind(tenant_id.to_string())
            .bind(product_id.to_string())
            .bind(sku_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(map_write_error)?;
    }
    Ok(())
}

async fn insert_goods_sqlite(
    tx: &mut sqlx::SqliteConnection,
    goods: &Goods,
) -> Result<(), DomainError> {
    sqlx::query(
        r#"INSERT INTO goods (
            id, tenant_id, category_id, goods_code, name, spec_base, image_url,
            base_unit_id, track_batch, track_expiry, track_serial, is_service,
            is_bom_root, purchase_allowed, sales_allowed, production_consumable,
            manufactured, track_inventory, allow_negative_stock,
            reference_purchase_price, reference_sale_price, minimum_stock,
            maximum_stock, tax_rate, note, active, merged_to_goods_id,
            created_at, updated_at
        ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,
                  ?20,?21,?22,?23,?24,?25,?26,?27,?28,?29)"#,
    )
    .bind(goods.id.to_string())
    .bind(goods.tenant_id.to_string())
    .bind(goods.category_id.map(|id| id.to_string()))
    .bind(&goods.goods_code)
    .bind(&goods.name)
    .bind(&goods.spec_base)
    .bind(&goods.image_url)
    .bind(goods.base_unit_id.map(|id| id.to_string()))
    .bind(i64::from(goods.flags.has_batch))
    .bind(i64::from(goods.flags.has_expire))
    .bind(i64::from(goods.flags.has_serial_number))
    .bind(i64::from(goods.flags.is_service))
    .bind(i64::from(goods.flags.is_bom_root))
    .bind(i64::from(goods.flags.purchase_allowed))
    .bind(i64::from(goods.flags.sales_allowed))
    .bind(i64::from(goods.flags.production_consumable))
    .bind(i64::from(goods.flags.manufactured))
    .bind(i64::from(goods.flags.track_inventory))
    .bind(i64::from(goods.flags.allow_negative_stock))
    .bind(goods.reference_purchase_price.map(Price6::raw))
    .bind(goods.reference_sale_price.map(Price6::raw))
    .bind(goods.minimum_stock.map(Qty4::raw))
    .bind(goods.maximum_stock.map(Qty4::raw))
    .bind(goods.tax_rate.raw())
    .bind(&goods.note)
    .bind(i64::from(goods.active))
    .bind(goods.merged_to_goods_id.map(|id| id.to_string()))
    .bind(support::timestamp(goods.created_at))
    .bind(support::timestamp(goods.updated_at))
    .execute(&mut *tx)
    .await
    .map_err(map_write_error)?;
    Ok(())
}

async fn insert_sku_sqlite(tx: &mut sqlx::SqliteConnection, sku: &Sku) -> Result<(), DomainError> {
    sqlx::query(
        r#"INSERT INTO skus (
            id, tenant_id, goods_id, sku_code, package_spec, unit_id,
            conversion_rate, barcode, is_enabled, created_at, updated_at
        ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)"#,
    )
    .bind(sku.id.to_string())
    .bind(sku.tenant_id.to_string())
    .bind(sku.goods_id.to_string())
    .bind(&sku.sku_code)
    .bind(&sku.package_spec)
    .bind(sku.unit_id.map(|id| id.to_string()))
    .bind(sku.conversion_rate.raw())
    .bind(&sku.barcode)
    .bind(i64::from(sku.active))
    .bind(support::timestamp(sku.created_at))
    .bind(support::timestamp(sku.updated_at))
    .execute(&mut *tx)
    .await
    .map_err(map_write_error)?;
    Ok(())
}

async fn update_goods_sqlite(
    tx: &mut sqlx::SqliteConnection,
    goods: &Goods,
) -> Result<(), DomainError> {
    let result = sqlx::query(
        r#"UPDATE goods SET
            category_id=?3, name=?4, spec_base=?5, image_url=?6, base_unit_id=?7,
            track_batch=?8, track_expiry=?9, track_serial=?10, is_service=?11,
            is_bom_root=?12, purchase_allowed=?13, sales_allowed=?14,
            production_consumable=?15, manufactured=?16, track_inventory=?17,
            allow_negative_stock=?18, reference_purchase_price=?19,
            reference_sale_price=?20, minimum_stock=?21, maximum_stock=?22,
            tax_rate=?23, note=?24, active=?25, merged_to_goods_id=?26, updated_at=?27
           WHERE tenant_id=?1 AND id=?2"#,
    )
    .bind(goods.tenant_id.to_string())
    .bind(goods.id.to_string())
    .bind(goods.category_id.map(|id| id.to_string()))
    .bind(&goods.name)
    .bind(&goods.spec_base)
    .bind(&goods.image_url)
    .bind(goods.base_unit_id.map(|id| id.to_string()))
    .bind(i64::from(goods.flags.has_batch))
    .bind(i64::from(goods.flags.has_expire))
    .bind(i64::from(goods.flags.has_serial_number))
    .bind(i64::from(goods.flags.is_service))
    .bind(i64::from(goods.flags.is_bom_root))
    .bind(i64::from(goods.flags.purchase_allowed))
    .bind(i64::from(goods.flags.sales_allowed))
    .bind(i64::from(goods.flags.production_consumable))
    .bind(i64::from(goods.flags.manufactured))
    .bind(i64::from(goods.flags.track_inventory))
    .bind(i64::from(goods.flags.allow_negative_stock))
    .bind(goods.reference_purchase_price.map(Price6::raw))
    .bind(goods.reference_sale_price.map(Price6::raw))
    .bind(goods.minimum_stock.map(Qty4::raw))
    .bind(goods.maximum_stock.map(Qty4::raw))
    .bind(goods.tax_rate.raw())
    .bind(&goods.note)
    .bind(i64::from(goods.active))
    .bind(goods.merged_to_goods_id.map(|id| id.to_string()))
    .bind(support::timestamp(goods.updated_at))
    .execute(&mut *tx)
    .await
    .map_err(map_write_error)?;
    if result.rows_affected() == 0 {
        return Err(DomainError::not_found("物料不存在"));
    }
    Ok(())
}

async fn update_sku_sqlite(tx: &mut sqlx::SqliteConnection, sku: &Sku) -> Result<(), DomainError> {
    let result = sqlx::query(
        r#"UPDATE skus SET package_spec=?3, unit_id=?4, conversion_rate=?5,
               barcode=?6, is_enabled=?7, updated_at=?8
           WHERE tenant_id=?1 AND id=?2"#,
    )
    .bind(sku.tenant_id.to_string())
    .bind(sku.id.to_string())
    .bind(&sku.package_spec)
    .bind(sku.unit_id.map(|id| id.to_string()))
    .bind(sku.conversion_rate.raw())
    .bind(&sku.barcode)
    .bind(i64::from(sku.active))
    .bind(support::timestamp(sku.updated_at))
    .execute(&mut *tx)
    .await
    .map_err(map_write_error)?;
    if result.rows_affected() == 0 {
        return Err(DomainError::not_found("SKU 不存在"));
    }
    Ok(())
}

async fn find_goods_tx(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    code: &str,
) -> Result<Option<Goods>, DomainError> {
    let row = sqlx::query(
        "SELECT g.*, u.name AS base_unit_name FROM goods g \
         LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
         WHERE g.tenant_id=?1 AND g.goods_code=?2",
    )
    .bind(tenant_id.to_string())
    .bind(code.trim().to_uppercase())
    .fetch_optional(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    row.as_ref().map(map_goods).transpose()
}

async fn find_goods_by_id_tx(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    id: GoodsId,
) -> Result<Option<Goods>, DomainError> {
    let row = sqlx::query(
        "SELECT g.*, u.name AS base_unit_name FROM goods g \
         LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
         WHERE g.tenant_id=?1 AND g.id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    row.as_ref().map(map_goods).transpose()
}

async fn find_sku_by_code_tx(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    code: &str,
) -> Result<Option<Sku>, DomainError> {
    let row = sqlx::query(
        "SELECT s.*, u.name AS unit_name FROM skus s \
         LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
         WHERE s.tenant_id=?1 AND s.sku_code=?2",
    )
    .bind(tenant_id.to_string())
    .bind(code.trim().to_uppercase())
    .fetch_optional(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    row.as_ref().map(map_sku).transpose()
}

async fn find_sku_by_id_tx(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    id: SkuId,
) -> Result<Option<Sku>, DomainError> {
    let row = sqlx::query(
        "SELECT s.*, u.name AS unit_name FROM skus s \
         LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
         WHERE s.tenant_id=?1 AND s.id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    row.as_ref().map(map_sku).transpose()
}

async fn reserve_goods_key(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    key: &str,
    operation: &str,
    reference_type: &str,
    reference_id: &str,
) -> Result<bool, DomainError> {
    reserve_idempotency(tx, tenant_id, key, operation, reference_type, reference_id)
        .await
        .map_err(|error| match error {
            jxc_application::AppError::Domain(error) => error,
            other => DomainError::infrastructure(other.to_string()),
        })
}

fn domain_db_error(error: sqlx::Error) -> DomainError {
    DomainError::from(InfraError::from(error))
}

fn domain_app_error(error: jxc_application::AppError) -> DomainError {
    match error {
        jxc_application::AppError::Domain(error) => error,
        other => DomainError::infrastructure(other.to_string()),
    }
}

async fn save_idempotency_response_sqlite(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    key: &str,
    response_json: &str,
) -> Result<(), DomainError> {
    sqlx::query(
        "UPDATE idempotency_records SET response_json=?3 WHERE tenant_id=?1 AND idempotency_key=?2",
    )
    .bind(tenant_id.to_string())
    .bind(key)
    .bind(response_json)
    .execute(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    Ok(())
}

async fn idempotency_response_sqlite(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    key: &str,
) -> Result<String, DomainError> {
    sqlx::query_scalar::<_, Option<String>>(
        "SELECT response_json FROM idempotency_records WHERE tenant_id=?1 AND idempotency_key=?2",
    )
    .bind(tenant_id.to_string())
    .bind(key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(domain_db_error)?
    .flatten()
    .ok_or_else(|| DomainError::conflict("首次写入响应快照缺失，请使用新的幂等键查询当前数据"))
}

async fn deactivation_impact_tx(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    target: DeactivationTarget,
) -> Result<DeactivationImpact, DomainError> {
    let (goods_id, sku_id) = match target {
        DeactivationTarget::Goods(id) => (Some(id), None),
        DeactivationTarget::Sku(id) => (None, Some(id)),
    };
    let open_stock_bill_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT b.id) FROM stock_bills b \
         JOIN stock_bill_details d ON d.tenant_id=b.tenant_id AND d.bill_id=b.id \
         WHERE b.tenant_id=?1 AND b.status IN ('draft','submitted') \
           AND ((?2 IS NOT NULL AND d.sku_id IN (SELECT s.id FROM skus s WHERE s.tenant_id=?1 AND s.goods_id=?2)) \
                OR (?3 IS NOT NULL AND d.sku_id=?3))",
    )
    .bind(tenant_id.to_string())
    .bind(goods_id.map(|id| id.to_string()))
    .bind(sku_id.map(|id| id.to_string()))
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| DomainError::from(InfraError::from(error)))?;
    let open_stock_bills = open_stock_bill_numbers_sqlite(tx, tenant_id, goods_id, sku_id).await?;
    let (open_legacy_order_count, open_legacy_orders) =
        legacy_deactivation_orders_sqlite(tx, tenant_id, goods_id, sku_id).await?;
    let bound_product_ids = sqlx::query_scalar(
        "SELECT DISTINCT b.product_id FROM product_sku_bindings b \
         JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
         WHERE b.tenant_id=?1 AND ((?2 IS NOT NULL AND s.goods_id=?2) OR (?3 IS NOT NULL AND b.sku_id=?3)) \
         ORDER BY b.product_id",
    )
    .bind(tenant_id.to_string())
    .bind(goods_id.map(|id| id.to_string()))
    .bind(sku_id.map(|id| id.to_string()))
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| DomainError::from(InfraError::from(error)))?
    .into_iter()
    .map(|value: String| parse_id(&value))
    .collect::<Result<Vec<_>, _>>()?;
    Ok(DeactivationImpact {
        open_stock_bills,
        open_legacy_orders,
        bound_product_ids,
        open_stock_bill_count,
        open_legacy_order_count,
    })
}

async fn open_stock_bill_numbers_sqlite(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    goods_id: Option<GoodsId>,
    sku_id: Option<SkuId>,
) -> Result<Vec<String>, DomainError> {
    sqlx::query_scalar(
        "SELECT DISTINCT b.bill_no FROM stock_bills b \
         JOIN stock_bill_details d ON d.tenant_id=b.tenant_id AND d.bill_id=b.id \
         WHERE b.tenant_id=?1 AND b.status IN ('draft','submitted') \
           AND ((?2 IS NOT NULL AND d.sku_id IN (SELECT s.id FROM skus s WHERE s.tenant_id=?1 AND s.goods_id=?2)) \
                OR (?3 IS NOT NULL AND d.sku_id=?3)) \
         ORDER BY b.bill_no LIMIT 50",
    )
    .bind(tenant_id.to_string())
    .bind(goods_id.map(|id| id.to_string()))
    .bind(sku_id.map(|id| id.to_string()))
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| DomainError::from(InfraError::from(error)))
}

async fn legacy_deactivation_orders_sqlite(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    goods_id: Option<GoodsId>,
    sku_id: Option<SkuId>,
) -> Result<(i64, Vec<String>), DomainError> {
    let tenant = tenant_id.to_string();
    let goods = goods_id.map(|id| id.to_string());
    let sku = sku_id.map(|id| id.to_string());
    let purchase_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT o.id) FROM purchase_orders o \
         JOIN purchase_order_lines l ON l.tenant_id=o.tenant_id AND l.order_id=o.id \
         WHERE o.tenant_id=?1 AND o.status IN ('draft','submitted') \
           AND l.product_id IN (SELECT b.product_id FROM product_sku_bindings b \
                JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
                WHERE b.tenant_id=?1 AND ((?2 IS NOT NULL AND s.goods_id=?2) OR (?3 IS NOT NULL AND b.sku_id=?3)))",
    )
    .bind(&tenant)
    .bind(&goods)
    .bind(&sku)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    let sales_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT o.id) FROM sales_orders o \
         JOIN sales_order_lines l ON l.tenant_id=o.tenant_id AND l.order_id=o.id \
         WHERE o.tenant_id=?1 AND o.status IN ('draft','submitted') \
           AND l.product_id IN (SELECT b.product_id FROM product_sku_bindings b \
                JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
                WHERE b.tenant_id=?1 AND ((?2 IS NOT NULL AND s.goods_id=?2) OR (?3 IS NOT NULL AND b.sku_id=?3)))",
    )
    .bind(&tenant)
    .bind(&goods)
    .bind(&sku)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    let purchase_numbers: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT o.order_no FROM purchase_orders o \
         JOIN purchase_order_lines l ON l.tenant_id=o.tenant_id AND l.order_id=o.id \
         WHERE o.tenant_id=?1 AND o.status IN ('draft','submitted') \
           AND l.product_id IN (SELECT b.product_id FROM product_sku_bindings b \
                JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
                WHERE b.tenant_id=?1 AND ((?2 IS NOT NULL AND s.goods_id=?2) OR (?3 IS NOT NULL AND b.sku_id=?3))) \
         ORDER BY o.order_no LIMIT 50",
    )
    .bind(&tenant)
    .bind(&goods)
    .bind(&sku)
    .fetch_all(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    let sales_numbers: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT o.order_no FROM sales_orders o \
         JOIN sales_order_lines l ON l.tenant_id=o.tenant_id AND l.order_id=o.id \
         WHERE o.tenant_id=?1 AND o.status IN ('draft','submitted') \
           AND l.product_id IN (SELECT b.product_id FROM product_sku_bindings b \
                JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
                WHERE b.tenant_id=?1 AND ((?2 IS NOT NULL AND s.goods_id=?2) OR (?3 IS NOT NULL AND b.sku_id=?3))) \
         ORDER BY o.order_no LIMIT 50",
    )
    .bind(tenant)
    .bind(goods)
    .bind(sku)
    .fetch_all(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    let mut numbers = purchase_numbers;
    numbers.extend(sales_numbers);
    numbers.sort();
    numbers.dedup();
    numbers.truncate(50);
    Ok((purchase_count + sales_count, numbers))
}

fn ensure_deactivation_allowed(impact: &DeactivationImpact) -> Result<(), DomainError> {
    if impact.blocked() {
        Err(DomainError::conflict(impact.message()))
    } else {
        Ok(())
    }
}

fn map_goods(row: &sqlx::sqlite::SqliteRow) -> Result<Goods, DomainError> {
    let optional_raw = |name: &str| -> Result<Option<i64>, DomainError> {
        row.try_get::<Option<i64>, _>(name)
            .map_err(|error| DomainError::infrastructure(error.to_string()))
    };
    Ok(Goods {
        id: parse_id(&support::text(row, "id")?)?,
        tenant_id: parse_id(&support::text(row, "tenant_id")?)?,
        category_id: optional_id(row, "category_id")?,
        goods_code: support::text(row, "goods_code")?,
        name: support::text(row, "name")?,
        spec_base: support::optional_text(row, "spec_base")?,
        image_url: support::optional_text(row, "image_url")?,
        base_unit_id: optional_id(row, "base_unit_id")?,
        base_unit_name: support::optional_text(row, "base_unit_name")?.unwrap_or_default(),
        flags: GoodsFlags {
            has_batch: support::boolean(row, "track_batch")?,
            has_expire: support::boolean(row, "track_expiry")?,
            has_serial_number: support::boolean(row, "track_serial")?,
            is_service: support::boolean(row, "is_service")?,
            is_bom_root: support::boolean(row, "is_bom_root")?,
            purchase_allowed: support::boolean(row, "purchase_allowed")?,
            sales_allowed: support::boolean(row, "sales_allowed")?,
            production_consumable: support::boolean(row, "production_consumable")?,
            manufactured: support::boolean(row, "manufactured")?,
            track_inventory: support::boolean(row, "track_inventory")?,
            allow_negative_stock: support::boolean(row, "allow_negative_stock")?,
        },
        reference_purchase_price: optional_raw("reference_purchase_price")?.map(Price6::from_raw),
        reference_sale_price: optional_raw("reference_sale_price")?.map(Price6::from_raw),
        minimum_stock: optional_raw("minimum_stock")?.map(Qty4::from_raw),
        maximum_stock: optional_raw("maximum_stock")?.map(Qty4::from_raw),
        tax_rate: Rate6::from_raw(support::integer(row, "tax_rate")?),
        note: support::optional_text(row, "note")?,
        active: support::boolean(row, "active")?,
        merged_to_goods_id: optional_id(row, "merged_to_goods_id")?,
        created_at: support::datetime(row, "created_at")?,
        updated_at: support::datetime(row, "updated_at")?,
    })
}

fn map_sku(row: &sqlx::sqlite::SqliteRow) -> Result<Sku, DomainError> {
    Ok(Sku {
        id: parse_id(&support::text(row, "id")?)?,
        tenant_id: parse_id(&support::text(row, "tenant_id")?)?,
        goods_id: parse_id(&support::text(row, "goods_id")?)?,
        sku_code: support::text(row, "sku_code")?,
        barcode: support::optional_text(row, "barcode")?,
        package_spec: support::optional_text(row, "package_spec")?,
        unit_id: optional_id(row, "unit_id")?,
        unit_name: support::optional_text(row, "unit_name")?.unwrap_or_default(),
        conversion_rate: Rate6::from_raw(support::integer(row, "conversion_rate")?),
        active: support::boolean(row, "is_enabled")?,
        created_at: support::datetime(row, "created_at")?,
        updated_at: support::datetime(row, "updated_at")?,
    })
}

fn parse_id<T: std::str::FromStr>(value: &str) -> Result<T, DomainError>
where
    T::Err: std::fmt::Display,
{
    value
        .parse()
        .map_err(|error| DomainError::infrastructure(format!("无效 UUID `{value}`: {error}")))
}

fn optional_id<T>(row: &sqlx::sqlite::SqliteRow, name: &str) -> Result<Option<T>, DomainError>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    support::optional_text(row, name)?
        .map(|value| parse_id(&value))
        .transpose()
}

fn map_write_error(error: sqlx::Error) -> DomainError {
    if let Some(database_error) = error.as_database_error()
        && database_error.is_unique_violation()
    {
        return DomainError::conflict("编码或唯一约束冲突");
    }
    if let Some(database_error) = error.as_database_error()
        && database_error.is_foreign_key_violation()
    {
        return DomainError::validation("关联的租户、分类、单位或物料不存在");
    }
    DomainError::infrastructure(error.to_string())
}
