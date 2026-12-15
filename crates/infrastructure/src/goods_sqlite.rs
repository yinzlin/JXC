#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use sqlx::{AssertSqlSafe, Row, SqlitePool};
use uuid::Uuid;

use jxc_application::{
    AppError, goods_merge_response_json, goods_response_json, goods_with_sku_response_json,
    sku_response_json,
};
use jxc_domain::*;

use crate::{
    error::InfraError,
    master_data_audit_sqlite::{append_goods_audit, append_sku_audit, append_snapshot_audit},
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
        actor: UserId,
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
        append_snapshot_audit(
            &mut tx,
            None,
            Some(goods),
            goods.tenant_id,
            actor,
            MasterDataAuditOperation::Create,
            MasterDataAuditTargetType::Goods,
            goods.id.as_uuid(),
            idempotency_key,
            goods.created_at,
            &["created_at", "updated_at", "base_unit_name"],
        )
        .await?;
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
        actor: UserId,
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
        let previous = find_goods_by_id_tx(&mut tx, goods.tenant_id, goods.id)
            .await?
            .ok_or_else(|| DomainError::not_found("物料不存在"))?;
        if previous.active && !goods.active {
            let impact = deactivation_impact_tx(
                &mut tx,
                goods.tenant_id,
                DeactivationTarget::Goods(goods.id),
            )
            .await?;
            ensure_deactivation_allowed(&impact)?;
        }
        update_goods_sqlite(&mut tx, goods).await?;
        append_goods_audit(
            &mut tx,
            &previous,
            goods,
            actor,
            idempotency_key,
            goods.updated_at,
        )
        .await?;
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
        actor: UserId,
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
        append_snapshot_audit(
            &mut tx,
            None,
            Some(sku),
            sku.tenant_id,
            actor,
            MasterDataAuditOperation::Create,
            MasterDataAuditTargetType::Sku,
            sku.id.as_uuid(),
            idempotency_key,
            sku.created_at,
            &["created_at", "updated_at", "unit_name"],
        )
        .await?;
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
        actor: UserId,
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
        let previous = find_sku_by_id_tx(&mut tx, sku.tenant_id, sku.id)
            .await?
            .ok_or_else(|| DomainError::not_found("SKU 不存在"))?;
        if previous.active && !sku.active {
            let impact =
                deactivation_impact_tx(&mut tx, sku.tenant_id, DeactivationTarget::Sku(sku.id))
                    .await?;
            ensure_deactivation_allowed(&impact)?;
        }
        update_sku_sqlite(&mut tx, sku).await?;
        append_sku_audit(
            &mut tx,
            &previous,
            sku,
            actor,
            idempotency_key,
            sku.updated_at,
        )
        .await?;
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
        actor: UserId,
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
        append_snapshot_audit(
            &mut tx,
            None,
            Some(goods),
            goods.tenant_id,
            actor,
            MasterDataAuditOperation::Create,
            MasterDataAuditTargetType::Goods,
            goods.id.as_uuid(),
            idempotency_key,
            goods.created_at,
            &["created_at", "updated_at", "base_unit_name"],
        )
        .await?;
        append_snapshot_audit(
            &mut tx,
            None,
            Some(sku),
            sku.tenant_id,
            actor,
            MasterDataAuditOperation::Create,
            MasterDataAuditTargetType::Sku,
            sku.id.as_uuid(),
            idempotency_key,
            sku.created_at,
            &["created_at", "updated_at", "unit_name"],
        )
        .await?;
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

    async fn goods_merge_impact(
        &self,
        tenant_id: TenantId,
        source: GoodsId,
        target: GoodsId,
    ) -> Result<GoodsMergeImpact, DomainError> {
        let mut tx = self.pool.begin().await.map_err(domain_db_error)?;
        let impact = goods_merge_impact_tx(&mut tx, tenant_id, source, target).await?;
        tx.commit().await.map_err(domain_db_error)?;
        Ok(impact)
    }

    async fn merge_goods(
        &self,
        tenant_id: TenantId,
        source: GoodsId,
        target: GoodsId,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<GoodsMergeResult>, DomainError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(domain_db_error)?;
        let reference = format!("{source}|{target}");
        let inserted = reserve_goods_key(
            &mut tx,
            tenant_id,
            idempotency_key,
            "goods.merge",
            "goods_merge",
            &reference,
        )
        .await?;
        if !inserted {
            let response = idempotency_response_sqlite(&mut tx, tenant_id, idempotency_key).await?;
            let source_goods = find_goods_by_id_tx(&mut tx, tenant_id, source)
                .await?
                .ok_or_else(|| DomainError::not_found("源物料不存在"))?;
            let target_goods = find_goods_by_id_tx(&mut tx, tenant_id, target)
                .await?
                .ok_or_else(|| DomainError::not_found("目标物料不存在"))?;
            let snapshot: jxc_contracts::GoodsMergeResultDto = serde_json::from_str(&response)
                .map_err(|error| {
                    DomainError::infrastructure(format!("幂等响应快照损坏: {error}"))
                })?;
            tx.commit().await.map_err(domain_db_error)?;
            return Ok(IdempotentGoodsWrite {
                value: GoodsMergeResult {
                    source: source_goods,
                    target: target_goods,
                    moved_sku_count: snapshot.moved_sku_count,
                    moved_external_mapping_count: snapshot.moved_external_mapping_count,
                },
                replayed: true,
                response_json: Some(response),
            });
        }

        let impact = goods_merge_impact_tx(&mut tx, tenant_id, source, target).await?;
        if !impact.allowed() {
            return Err(DomainError::conflict(impact.blockers().join("；")));
        }
        let now = chrono::Utc::now();
        let moved_skus = sqlx::query(
            "SELECT s.*, u.name AS unit_name FROM skus s \
             LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
             WHERE s.tenant_id=?1 AND s.goods_id=?2 ORDER BY s.id",
        )
        .bind(tenant_id.to_string())
        .bind(source.to_string())
        .fetch_all(&mut *tx)
        .await
        .map_err(domain_db_error)?
        .iter()
        .map(map_sku)
        .collect::<Result<Vec<_>, _>>()?;
        let moved_sku_count = sqlx::query(
            "UPDATE skus SET goods_id=?3,updated_at=?4 WHERE tenant_id=?1 AND goods_id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(source.to_string())
        .bind(target.to_string())
        .bind(support::timestamp(now))
        .execute(&mut *tx)
        .await
        .map_err(domain_db_error)?
        .rows_affected() as i64;
        let moved_external_mapping_count = sqlx::query(
            "UPDATE external_entity_mapping SET target_id=?3 \
             WHERE tenant_id=?1 AND entity_type='goods' AND target_id=?2 \
               AND NOT EXISTS (SELECT 1 FROM external_entity_mapping t \
                    WHERE t.tenant_id=external_entity_mapping.tenant_id \
                      AND t.entity_type=external_entity_mapping.entity_type \
                      AND t.source_system=external_entity_mapping.source_system \
                      AND t.source_code=external_entity_mapping.source_code \
                      AND t.target_id=?3)",
        )
        .bind(tenant_id.to_string())
        .bind(source.to_string())
        .bind(target.to_string())
        .execute(&mut *tx)
        .await
        .map_err(domain_db_error)?
        .rows_affected() as i64;

        let previous_source = impact.source;
        let mut source_goods = previous_source.clone();
        source_goods.merge_into(target)?;
        update_goods_sqlite(&mut tx, &source_goods).await?;
        append_snapshot_audit(
            &mut tx,
            Some(&previous_source),
            Some(&source_goods),
            tenant_id,
            actor,
            MasterDataAuditOperation::Merge,
            MasterDataAuditTargetType::Goods,
            source.as_uuid(),
            idempotency_key,
            now,
            &["created_at", "updated_at", "base_unit_name"],
        )
        .await?;
        for previous_sku in &moved_skus {
            let mut current_sku = previous_sku.clone();
            current_sku.goods_id = target;
            current_sku.updated_at = now;
            append_snapshot_audit(
                &mut tx,
                Some(previous_sku),
                Some(&current_sku),
                tenant_id,
                actor,
                MasterDataAuditOperation::Merge,
                MasterDataAuditTargetType::Sku,
                previous_sku.id.as_uuid(),
                idempotency_key,
                now,
                &["created_at", "updated_at", "unit_name"],
            )
            .await?;
        }
        let target_goods = impact.target;
        let detail = serde_json::json!({
            "source_goods_code": source_goods.goods_code,
            "target_goods_code": target_goods.goods_code,
            "target_goods_id": target.to_string(),
            "moved_sku_count": moved_sku_count,
            "moved_external_mapping_count": moved_external_mapping_count,
            "history_sku_ids_rewritten": false,
        });
        sqlx::query(
            "INSERT INTO audit_logs (id,tenant_id,user_id,action,object_type,object_id,detail,created_at) \
             VALUES (?1,?2,?3,'goods.merged','goods',?4,?5,?6)",
        )
        .bind(Uuid::now_v7().to_string())
        .bind(tenant_id.to_string())
        .bind(actor.to_string())
        .bind(source.to_string())
        .bind(detail.to_string())
        .bind(support::timestamp(now))
        .execute(&mut *tx)
        .await
        .map_err(domain_db_error)?;

        let result = GoodsMergeResult {
            source: source_goods,
            target: target_goods,
            moved_sku_count,
            moved_external_mapping_count,
        };
        let response_json = goods_merge_response_json(&result).map_err(domain_app_error)?;
        save_idempotency_response_sqlite(&mut tx, tenant_id, idempotency_key, &response_json)
            .await?;
        tx.commit().await.map_err(domain_db_error)?;
        Ok(IdempotentGoodsWrite {
            value: result,
            replayed: false,
            response_json: None,
        })
    }

    async fn scan_sku(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<SkuScanLookup, DomainError> {
        let rows = sqlx::query(
            "SELECT DISTINCT s.id AS sku_id FROM skus s \
             LEFT JOIN product_barcodes pb ON pb.tenant_id=s.tenant_id AND pb.sku_id=s.id \
                AND pb.active=1 \
                AND (pb.valid_from IS NULL OR pb.valid_from <= DATE('now')) \
                AND (pb.valid_to IS NULL OR pb.valid_to >= DATE('now')) \
             WHERE s.tenant_id=?1 AND s.is_enabled=1 \
               AND (s.barcode=?2 OR s.sku_code=?2 OR pb.code_value=?2 \
                    OR EXISTS (SELECT 1 FROM product_sku_bindings b \
                               JOIN products p ON p.tenant_id=b.tenant_id AND p.id=b.product_id \
                               WHERE b.tenant_id=s.tenant_id AND b.sku_id=s.id AND p.sku=?2)) \
             ORDER BY s.id LIMIT 100",
        )
        .bind(tenant_id.to_string())
        .bind(code)
        .fetch_all(&self.pool)
        .await
        .map_err(domain_db_error)?;
        let mut matches = Vec::new();
        for row in rows {
            let sku_id: String = row.try_get("sku_id").map_err(domain_db_error)?;
            let Some(sku) = find_sku_pool_sqlite(&self.pool, tenant_id, parse_id(&sku_id)?).await?
            else {
                continue;
            };
            let Some(goods) = find_goods_pool_sqlite(&self.pool, tenant_id, sku.goods_id).await?
            else {
                continue;
            };
            if !goods.active {
                continue;
            }
            let product = sqlx::query(
                "SELECT p.id,p.sku FROM product_sku_bindings b \
                 JOIN products p ON p.tenant_id=b.tenant_id AND p.id=b.product_id \
                 WHERE b.tenant_id=?1 AND b.sku_id=?2 ORDER BY p.sku LIMIT 1",
            )
            .bind(tenant_id.to_string())
            .bind(sku.id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(domain_db_error)?;
            let (product_id, product_code) = product
                .map(|row| {
                    Ok::<_, DomainError>((
                        Some(parse_id::<ProductId>(&support::text(&row, "id")?)?),
                        Some(support::text(&row, "sku")?),
                    ))
                })
                .transpose()?
                .unwrap_or((None, None));
            let mut matched_by = Vec::new();
            if sku.sku_code == code {
                matched_by.push("sku_code".to_string());
            }
            if sku.barcode.as_deref() == Some(code) {
                matched_by.push("sku_barcode".to_string());
            }
            if product_id.is_some() {
                matched_by.push("legacy_product_or_barcode".to_string());
            }
            if matched_by.is_empty() {
                matched_by.push("legacy_barcode".to_string());
            }
            matches.push(SkuScanMatch {
                sku,
                goods,
                matched_by,
                product_id,
                product_code,
            });
        }
        let unbound_products = sqlx::query(
            "SELECT p.id,p.sku FROM products p WHERE p.tenant_id=?1 AND p.active=1 \
               AND (p.sku=?2 OR EXISTS (SELECT 1 FROM product_barcodes pb \
                    WHERE pb.tenant_id=p.tenant_id AND pb.product_id=p.id AND pb.code_value=?2 \
                      AND pb.active=1 \
                      AND (pb.valid_from IS NULL OR pb.valid_from <= DATE('now')) \
                      AND (pb.valid_to IS NULL OR pb.valid_to >= DATE('now')))) \
               AND NOT EXISTS (SELECT 1 FROM product_sku_bindings b \
                    WHERE b.tenant_id=p.tenant_id AND b.product_id=p.id) \
             ORDER BY p.sku LIMIT 20",
        )
        .bind(tenant_id.to_string())
        .bind(code)
        .fetch_all(&self.pool)
        .await
        .map_err(domain_db_error)?
        .into_iter()
        .map(|row| {
            Ok((
                parse_id::<ProductId>(&support::text(&row, "id")?)?,
                support::text(&row, "sku")?,
            ))
        })
        .collect::<Result<Vec<_>, DomainError>>()?;
        Ok(SkuScanLookup {
            matches,
            unbound_products,
        })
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

    async fn find_binding_for_sku(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
    ) -> Result<Option<ProductSkuBinding>, DomainError> {
        find_binding_for_sku_pool_sqlite(&self.pool, tenant_id, sku_id).await
    }

    async fn find_binding_for_product(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Option<ProductSkuBinding>, DomainError> {
        let mut tx = self.pool.begin().await.map_err(domain_db_error)?;
        let binding = load_binding(&mut tx, tenant_id, product_id).await?;
        tx.commit().await.map_err(domain_db_error)?;
        Ok(binding)
    }

    async fn detach_product_from_goods(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<(), DomainError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(domain_db_error)?;
        // 只清除当前旧商品自有的共享关联。rename 别名受不可更新触发器保护，
        // 其 goods_id 保留；其余行在解绑后继续由旧 product_id 链路使用。
        for sql in [
            "DELETE FROM product_sku_bindings WHERE tenant_id=?1 AND product_id=?2",
            "UPDATE product_aliases SET goods_id=NULL WHERE tenant_id=?1 AND owner_id=?2 AND COALESCE(source,'') <> 'rename'",
            "UPDATE product_barcodes SET sku_id=NULL WHERE tenant_id=?1 AND product_id=?2",
            "UPDATE product_partner_links SET goods_id=NULL WHERE tenant_id=?1 AND product_id=?2",
            "UPDATE product_scale_codes SET sku_id=NULL WHERE tenant_id=?1 AND product_id=?2",
            "UPDATE price_strategies SET sku_id=NULL WHERE tenant_id=?1 AND product_id=?2",
        ] {
            sqlx::query(sql)
                .bind(tenant_id.to_string())
                .bind(product_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(map_write_error)?;
        }
        tx.commit().await.map_err(domain_db_error)?;
        Ok(())
    }

    async fn find_goods_specs_for_products(
        &self,
        tenant_id: TenantId,
        product_ids: &[ProductId],
    ) -> Result<Vec<OldProductGoodsSummary>, DomainError> {
        if product_ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = (2..=product_ids.len() + 1)
            .map(|index| format!("?{index}"))
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT b.product_id,g.id AS goods_id,g.name,g.spec_base,g.category_id,\
                    g.base_unit_id,COALESCE(u.name,g.name) AS base_unit_name,g.active \
             FROM product_sku_bindings b \
             JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
             JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id \
             LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
             WHERE b.tenant_id=?1 AND b.product_id IN ({placeholders})"
        );
        // 动态部分仅为按当前页 ID 数量生成的固定序号占位符，所有 ID 均通过 bind 传递。
        let mut query = sqlx::query(AssertSqlSafe(sql)).bind(tenant_id.to_string());
        for id in product_ids {
            query = query.bind(id.to_string());
        }
        let rows = query.fetch_all(&self.pool).await.map_err(domain_db_error)?;
        rows.iter()
            .map(|row| {
                Ok(OldProductGoodsSummary {
                    product_id: parse_id(&support::text(row, "product_id")?)?,
                    goods_id: parse_id(&support::text(row, "goods_id")?)?,
                    name: support::text(row, "name")?,
                    spec_base: support::optional_text(row, "spec_base")?,
                    category_id: support::optional_text(row, "category_id")?
                        .as_deref()
                        .map(parse_id::<Uuid>)
                        .transpose()?
                        .map(CategoryId::from),
                    base_unit_id: support::optional_text(row, "base_unit_id")?
                        .as_deref()
                        .map(parse_id::<UnitId>)
                        .transpose()?,
                    base_unit_name: support::text(row, "base_unit_name")?,
                    active: support::boolean(row, "active")?,
                })
            })
            .collect()
    }

    async fn ensure_legacy_product_for_sku(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<ProductSkuBinding, DomainError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(domain_db_error)?;
        let reference = sku_id.to_string();
        let inserted = reserve_goods_key(
            &mut tx,
            tenant_id,
            idempotency_key,
            "goods.ensure_legacy_product",
            "sku",
            &reference,
        )
        .await?;
        if let Some(existing) = load_binding_for_sku_tx(&mut tx, tenant_id, sku_id).await? {
            tx.commit().await.map_err(domain_db_error)?;
            return Ok(existing);
        }
        if !inserted {
            return Err(DomainError::conflict(
                "幂等键对应的首次旧商品绑定已不存在，请使用新的幂等键重试",
            ));
        }
        let row = sqlx::query(
            "SELECT s.sku_code,s.package_spec,s.unit_id,\
                    COALESCE(u.name,base_u.name) AS unit_name,\
                    g.name AS goods_name,g.spec_base,g.category_id,g.image_url,\
                    g.purchase_allowed,g.sales_allowed,g.production_consumable,g.manufactured,\
                    g.track_inventory,g.allow_negative_stock \
             FROM skus s JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id \
             LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
             LEFT JOIN units base_u ON base_u.tenant_id=g.tenant_id AND base_u.id=g.base_unit_id \
             WHERE s.tenant_id=?1 AND s.id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(sku_id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(domain_db_error)?
        .ok_or_else(|| DomainError::not_found("SKU 不存在"))?;
        let code = support::text(&row, "sku_code")?;
        let name = support::text(&row, "goods_name")?;
        let spec = support::optional_text(&row, "package_spec")?
            .or_else(|| support::optional_text(&row, "spec_base").ok().flatten());
        let unit_name = support::optional_text(&row, "unit_name")?
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| DomainError::validation("SKU 缺少交易单位，无法建立旧商品资料"))?;
        let product = Product::new_with_category(
            tenant_id,
            code.clone(),
            name,
            spec,
            unit_name,
            optional_id(&row, "category_id")?,
        )?;
        let mut product = product;
        product.image_url =
            support::optional_text(&row, "image_url")?.filter(|url| url.trim().len() <= 4_000_000);
        product.attributes.purchase_allowed = support::boolean(&row, "purchase_allowed")?;
        product.attributes.sales_allowed = support::boolean(&row, "sales_allowed")?;
        product.attributes.production_consumable = support::boolean(&row, "production_consumable")?;
        product.attributes.manufactured = support::boolean(&row, "manufactured")?;
        product.attributes.track_inventory = support::boolean(&row, "track_inventory")?;
        product.attributes.allow_negative_stock = support::boolean(&row, "allow_negative_stock")?;
        let now = chrono::Utc::now();
        sqlx::query(
            "INSERT INTO products \
             (id,tenant_id,sku,name,specification,unit,base_unit_id,category_id,purchase_allowed,\
              sales_allowed,production_consumable,manufactured,track_inventory,allow_negative_stock,\
              active,created_at,updated_at,image_url) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,1,?15,?15,?16)",
        )
        .bind(product.id.to_string())
        .bind(tenant_id.to_string())
        .bind(&product.sku)
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(product.base_unit_id.to_string())
        .bind(product.category_id.map(|id| id.to_string()))
        .bind(i64::from(product.attributes.purchase_allowed))
        .bind(i64::from(product.attributes.sales_allowed))
        .bind(i64::from(product.attributes.production_consumable))
        .bind(i64::from(product.attributes.manufactured))
        .bind(i64::from(product.attributes.track_inventory))
        .bind(i64::from(product.attributes.allow_negative_stock))
        .bind(support::timestamp(now))
        .bind(&product.image_url)
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            if error.as_database_error().is_some_and(|value| value.is_unique_violation()) {
                DomainError::conflict(format!(
                    "旧商品编码 {code} 已存在；请到“商品关联”选择已有 SKU 绑定，系统不会自动合并"
                ))
            } else {
                domain_db_error(error)
            }
        })?;
        sqlx::query(
            "INSERT INTO product_units \
             (id,tenant_id,product_id,name,factor_to_base,is_base,active,created_at,updated_at) \
             VALUES (?1,?2,?3,?4,'1',1,1,?5,?5)",
        )
        .bind(product.base_unit_id.to_string())
        .bind(tenant_id.to_string())
        .bind(product.id.to_string())
        .bind(&product.unit)
        .bind(support::timestamp(now))
        .execute(&mut *tx)
        .await
        .map_err(domain_db_error)?;
        let binding = ProductSkuBinding {
            tenant_id,
            product_id: product.id,
            sku_id,
            created_at: now,
        };
        sqlx::query(
            "INSERT INTO product_sku_bindings (tenant_id,product_id,sku_id,created_at) \
             VALUES (?1,?2,?3,?4)",
        )
        .bind(tenant_id.to_string())
        .bind(product.id.to_string())
        .bind(sku_id.to_string())
        .bind(support::timestamp(now))
        .execute(&mut *tx)
        .await
        .map_err(map_write_error)?;
        backfill_product_links(&mut tx, tenant_id, product.id, sku_id).await?;
        sqlx::query(
            "INSERT INTO audit_logs (id,tenant_id,user_id,action,object_type,object_id,detail,created_at) \
             VALUES (?1,?2,?3,'goods.legacy_product_ensured','sku',?4,?5,?6)",
        )
        .bind(Uuid::now_v7().to_string())
        .bind(tenant_id.to_string())
        .bind(actor.to_string())
        .bind(sku_id.to_string())
        .bind(
            serde_json::json!({
                "product_id": product.id.to_string(),
                "product_code": product.sku,
            })
            .to_string(),
        )
        .bind(support::timestamp(now))
        .execute(&mut *tx)
        .await
        .map_err(domain_db_error)?;
        tx.commit().await.map_err(domain_db_error)?;
        Ok(binding)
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

    async fn create_legacy_product_with_default_sku(
        &self,
        product: &Product,
        goods: &Goods,
        sku: &Sku,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<Product, DomainError> {
        product.validate()?;
        goods.validate()?;
        sku.validate()?;
        if product.tenant_id != goods.tenant_id
            || goods.tenant_id != sku.tenant_id
            || goods.id != sku.goods_id
            || product.sku != sku.sku_code
        {
            return Err(DomainError::validation(
                "旧商品、物料与默认 SKU 的租户、编码或归属不一致",
            ));
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(domain_db_error)?;
        let inserted = reserve_goods_key(
            &mut tx,
            product.tenant_id,
            idempotency_key,
            "product.create_shared",
            "product",
            &product.id.to_string(),
        )
        .await?;
        if !inserted {
            let (operation, reference_type, reference_id): (String, String, String) =
                sqlx::query_as(
                    "SELECT operation,reference_type,reference_id FROM idempotency_records \
                     WHERE tenant_id=?1 AND idempotency_key=?2",
                )
                .bind(product.tenant_id.to_string())
                .bind(idempotency_key)
                .fetch_one(&mut *tx)
                .await
                .map_err(domain_db_error)?;
            if operation != "product.create_shared" || reference_type != "product" {
                return Err(DomainError::conflict("幂等键已用于其他操作或对象"));
            }
            let existing_id = parse_id::<ProductId>(&reference_id)?;
            let existing = find_product_by_id_tx(&mut tx, product.tenant_id, existing_id).await?;
            tx.commit().await.map_err(domain_db_error)?;
            return existing.ok_or_else(|| {
                DomainError::conflict("幂等键对应的首次商品已不存在，请使用新的幂等键")
            });
        }
        let unit_id = resolve_product_sync_unit_sqlite(&mut tx, product.tenant_id, &product.unit)
            .await?
            .id;
        let mut goods = goods.clone();
        goods.base_unit_id = Some(unit_id);
        goods.base_unit_name = product.unit.clone();
        let mut sku = sku.clone();
        sku.unit_id = Some(unit_id);
        sku.unit_name = product.unit.clone();
        sqlx::query(
            "INSERT INTO products (id,tenant_id,sku,name,specification,unit,base_unit_id,category_id,\
             purchase_allowed,sales_allowed,production_consumable,manufactured,unit_group_id,\
             reference_purchase_price,reference_sale_price,minimum_stock,maximum_stock,\
             track_inventory,allow_negative_stock,tax_rate,note,active,created_at,updated_at,image_url) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25)",
        )
        .bind(product.id.to_string())
        .bind(product.tenant_id.to_string())
        .bind(&product.sku)
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(product.base_unit_id.to_string())
        .bind(product.category_id.map(|id| id.to_string()))
        .bind(i64::from(product.attributes.purchase_allowed))
        .bind(i64::from(product.attributes.sales_allowed))
        .bind(i64::from(product.attributes.production_consumable))
        .bind(i64::from(product.attributes.manufactured))
        .bind(product.attributes.unit_group_id.map(|id| id.to_string()))
        .bind(product.attributes.reference_purchase_price.map(|value| value.to_string()))
        .bind(product.attributes.reference_sale_price.map(|value| value.to_string()))
        .bind(product.attributes.minimum_stock.map(|value| value.to_string()))
        .bind(product.attributes.maximum_stock.map(|value| value.to_string()))
        .bind(i64::from(product.attributes.track_inventory))
        .bind(i64::from(product.attributes.allow_negative_stock))
        .bind(product.attributes.tax_rate.to_string())
        .bind(&product.attributes.note)
        .bind(i64::from(product.active))
        .bind(support::timestamp(product.created_at))
        .bind(support::timestamp(product.updated_at))
        .bind(&product.image_url)
        .execute(&mut *tx)
        .await
        .map_err(map_write_error)?;
        sqlx::query(
            "INSERT INTO product_units (id,tenant_id,product_id,name,factor_to_base,is_base,active,created_at,updated_at) \
             VALUES (?1,?2,?3,?4,'1',1,1,?5,?6)",
        )
        .bind(product.base_unit_id.to_string())
        .bind(product.tenant_id.to_string())
        .bind(product.id.to_string())
        .bind(&product.unit)
        .bind(support::timestamp(product.created_at))
        .bind(support::timestamp(product.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(map_write_error)?;
        insert_goods_sqlite(&mut tx, &goods).await?;
        insert_sku_sqlite(&mut tx, &sku).await?;
        sqlx::query(
            "INSERT INTO sku_units (id,tenant_id,sku_id,name,factor_to_base,is_base,active,created_at,updated_at) \
             VALUES (?1,?2,?3,?4,1000000,1,1,?5,?6)",
        )
        .bind(SkuUnitId::new().to_string())
        .bind(product.tenant_id.to_string())
        .bind(sku.id.to_string())
        .bind(&product.unit)
        .bind(support::timestamp(product.created_at))
        .bind(support::timestamp(product.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(map_write_error)?;
        sqlx::query(
            "INSERT INTO product_sku_bindings (tenant_id,product_id,sku_id,created_at) VALUES (?1,?2,?3,?4)",
        )
        .bind(product.tenant_id.to_string())
        .bind(product.id.to_string())
        .bind(sku.id.to_string())
        .bind(support::timestamp(product.created_at))
        .execute(&mut *tx)
        .await
        .map_err(map_write_error)?;
        append_snapshot_audit(
            &mut tx,
            None,
            Some(product),
            product.tenant_id,
            actor,
            MasterDataAuditOperation::Create,
            MasterDataAuditTargetType::Product,
            product.id.as_uuid(),
            idempotency_key,
            product.created_at,
            &["created_at", "updated_at"],
        )
        .await?;
        append_snapshot_audit(
            &mut tx,
            None,
            Some(&goods),
            goods.tenant_id,
            actor,
            MasterDataAuditOperation::Create,
            MasterDataAuditTargetType::Goods,
            goods.id.as_uuid(),
            idempotency_key,
            goods.created_at,
            &["created_at", "updated_at", "base_unit_name"],
        )
        .await?;
        append_snapshot_audit(
            &mut tx,
            None,
            Some(&sku),
            sku.tenant_id,
            actor,
            MasterDataAuditOperation::Create,
            MasterDataAuditTargetType::Sku,
            sku.id.as_uuid(),
            idempotency_key,
            sku.created_at,
            &["created_at", "updated_at", "unit_name"],
        )
        .await?;
        tx.commit().await.map_err(domain_db_error)?;
        Ok(product.clone())
    }

    async fn list_master_data_audit_logs(
        &self,
        tenant_id: TenantId,
        target_type: Option<MasterDataAuditTargetType>,
        target_id: Option<uuid::Uuid>,
        actor_user_id: Option<UserId>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<MasterDataAuditLog>, i64), DomainError> {
        crate::master_data_audit_sqlite::list(
            &self.pool,
            tenant_id,
            target_type,
            target_id,
            actor_user_id,
            limit,
            offset,
        )
        .await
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

    async fn delete_impact(
        &self,
        tenant_id: TenantId,
        goods_id: GoodsId,
    ) -> Result<GoodsDeleteImpact, DomainError> {
        let mut tx = self.pool.begin().await.map_err(domain_db_error)?;
        let impact = goods_delete_impact_tx(&mut tx, tenant_id, goods_id).await?;
        tx.commit().await.map_err(domain_db_error)?;
        Ok(impact)
    }

    async fn delete_goods(
        &self,
        tenant_id: TenantId,
        goods_id: GoodsId,
        mode: GoodsDeleteMode,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<(Goods, Vec<Sku>)>, DomainError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(domain_db_error)?;

        // 幂等检查必须先于 goods 存在性：Physical 删除后原行已不存在，同键重放
        // 仍应返回首次快照。
        let existing = sqlx::query(
            "SELECT response_json FROM idempotency_records \
             WHERE tenant_id=?1 AND idempotency_key=?2 AND operation='goods.delete'",
        )
        .bind(tenant_id.to_string())
        .bind(idempotency_key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(domain_db_error)?;

        if let Some(row) = &existing {
            let response_json: Option<String> =
                row.try_get("response_json").map_err(domain_db_error)?;
            if let Some(json) = response_json.filter(|value| value != "{}") {
                let value: (Goods, Vec<Sku>) = serde_json::from_str(&json)
                    .map_err(|error| DomainError::infrastructure(error.to_string()))?;
                tx.commit().await.map_err(domain_db_error)?;
                return Ok(IdempotentGoodsWrite {
                    value,
                    replayed: true,
                    response_json: Some(json),
                });
            }
        }

        // 先查 goods 存在性（SQLite IMMEDIATE tx 已持有写锁）
        let goods_row = sqlx::query(
            "SELECT g.*, u.name AS base_unit_name FROM goods g \
             LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
             WHERE g.tenant_id=?1 AND g.id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(goods_id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(domain_db_error)?
        .ok_or_else(|| DomainError::not_found("物料不存在"))?;

        let merged_to_goods_id: Option<String> = goods_row
            .try_get("merged_to_goods_id")
            .map_err(domain_db_error)?;
        let goods_snapshot = map_goods(&goods_row)?;

        if existing.is_some() {
            // 兼容 0039 之前没有响应快照的旧删除记录；仅 Business 行仍可回读。
            let skus = sqlx::query(
                "SELECT s.id,s.tenant_id,s.goods_id,s.sku_code,s.conversion_rate,s.barcode,s.is_enabled,s.package_spec,s.unit_id,s.created_at,s.updated_at, u.name AS unit_name \
                 FROM skus s LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
                 WHERE s.tenant_id=?1 AND s.goods_id=?2 ORDER BY s.id",
            )
            .bind(tenant_id.to_string())
            .bind(goods_id.to_string())
            .fetch_all(&mut *tx)
            .await
            .map_err(domain_db_error)?
            .into_iter()
            .map(|r| map_sku(&r))
            .collect::<Result<Vec<_>, _>>()?;
            tx.commit().await.map_err(domain_db_error)?;
            return Ok(IdempotentGoodsWrite {
                value: (goods_snapshot, skus),
                replayed: true,
                response_json: None,
            });
        }

        // 阻断：已合并的 goods 不能删除
        if merged_to_goods_id.is_some() {
            return Err(DomainError::conflict(
                "物料已合并到另一物料，不能单独删除；请先处理合并关系",
            ));
        }

        // product_sku_bindings 会在下面 Physical/Business 分支里自动清理（宿主 product 删除 = bridge 自然解除）
        // 不再作为阻断条件；但如果 goods 绑定多个其他 product（多 product 同 goods），会在 allows_physical_delete 里
        // 通过 sku_with_non_null_fk_count 统计 product_sku_bindings 引用而暴露。

        // 获取所有关联 skus（用于审计和 Business 模式停用）
        let sku_rows = sqlx::query(
            "SELECT s.id,s.tenant_id,s.goods_id,s.sku_code,s.conversion_rate,s.barcode,is_enabled,s.package_spec,s.unit_id,s.created_at,s.updated_at, u.name AS unit_name \
             FROM skus s LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
             WHERE s.tenant_id=?1 AND s.goods_id=?2 ORDER BY s.id",
        )
        .bind(tenant_id.to_string())
        .bind(goods_id.to_string())
        .fetch_all(&mut *tx)
        .await
        .map_err(domain_db_error)?;

        match mode {
            GoodsDeleteMode::Physical => {
                // 物理删除前完整引用检查
                let impact = goods_delete_impact_tx(&mut tx, tenant_id, goods_id).await?;
                if !impact.allows_physical_delete() {
                    let reason = if impact.immutable_rename_alias_rows > 0 {
                        "存在不可变的历史改名别名"
                    } else if impact.merged_source_goods_rows > 0 {
                        "存在已合并到该物料的源物料"
                    } else {
                        "物料存在库存、单据明细、预留或预警引用"
                    };
                    return Err(DomainError::conflict(format!(
                        "{reason}，不能物理删除；请改用业务级删除"
                    )));
                }
                // 先清 bridge（宿主 product 删除自然解除绑定）
                sqlx::query(
                    "DELETE FROM product_sku_bindings \
                     WHERE tenant_id=?1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=?1 AND goods_id=?2)",
                )
                .bind(tenant_id.to_string())
                .bind(goods_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(domain_db_error)?;
                // 先置空可空 FK（旧主数据表）— 全部用子查询避免动态 SQL
                sqlx::query(
                    "UPDATE product_barcodes SET sku_id=NULL \
                     WHERE tenant_id=?1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=?1 AND goods_id=?2)",
                )
                .bind(tenant_id.to_string())
                .bind(goods_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(domain_db_error)?;
                sqlx::query(
                    "UPDATE product_scale_codes SET sku_id=NULL \
                     WHERE tenant_id=?1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=?1 AND goods_id=?2)",
                )
                .bind(tenant_id.to_string())
                .bind(goods_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(domain_db_error)?;
                sqlx::query(
                    "UPDATE price_strategies SET sku_id=NULL \
                     WHERE tenant_id=?1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=?1 AND goods_id=?2)",
                )
                .bind(tenant_id.to_string())
                .bind(goods_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(domain_db_error)?;
                sqlx::query(
                    "UPDATE product_aliases SET goods_id=NULL WHERE tenant_id=?1 AND goods_id=?2 AND COALESCE(source,'') != 'rename'",
                )
                .bind(tenant_id.to_string())
                .bind(goods_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(domain_db_error)?;
                sqlx::query(
                    "UPDATE product_partner_links SET goods_id=NULL WHERE tenant_id=?1 AND goods_id=?2",
                )
                .bind(tenant_id.to_string())
                .bind(goods_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(domain_db_error)?;
                // external_entity_mapping 弱关联，直接删
                sqlx::query(
                    "DELETE FROM external_entity_mapping WHERE tenant_id=?1 AND entity_type='goods' AND target_id=?2",
                )
                .bind(tenant_id.to_string())
                .bind(goods_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(domain_db_error)?;
                sqlx::query(
                    "DELETE FROM external_entity_mapping WHERE tenant_id=?1 AND entity_type='sku' \
                     AND target_id IN (SELECT id FROM skus WHERE tenant_id=?1 AND goods_id=?2)",
                )
                .bind(tenant_id.to_string())
                .bind(goods_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(domain_db_error)?;
                // skus：级联删 sku_units + sku_barcodes
                sqlx::query("DELETE FROM skus WHERE tenant_id=?1 AND goods_id=?2")
                    .bind(tenant_id.to_string())
                    .bind(goods_id.to_string())
                    .execute(&mut *tx)
                    .await
                    .map_err(domain_db_error)?;
                sqlx::query("DELETE FROM goods WHERE tenant_id=?1 AND id=?2")
                    .bind(tenant_id.to_string())
                    .bind(goods_id.to_string())
                    .execute(&mut *tx)
                    .await
                    .map_err(domain_db_error)?;
            }
            GoodsDeleteMode::Business => {
                sqlx::query(
                    "DELETE FROM product_sku_bindings \
                     WHERE tenant_id=?1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=?1 AND goods_id=?2)",
                )
                .bind(tenant_id.to_string())
                .bind(goods_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(domain_db_error)?;
                sqlx::query("UPDATE goods SET active=0, updated_at=CURRENT_TIMESTAMP WHERE tenant_id=?1 AND id=?2")
                    .bind(tenant_id.to_string())
                    .bind(goods_id.to_string())
                    .execute(&mut *tx).await.map_err(domain_db_error)?;
                sqlx::query("UPDATE skus SET is_enabled=0, updated_at=CURRENT_TIMESTAMP WHERE tenant_id=?1 AND goods_id=?2")
                    .bind(tenant_id.to_string())
                    .bind(goods_id.to_string())
                    .execute(&mut *tx).await.map_err(domain_db_error)?;
                sqlx::query(
                    "UPDATE product_barcodes SET sku_id=NULL \
                     WHERE tenant_id=?1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=?1 AND goods_id=?2)",
                )
                .bind(tenant_id.to_string())
                .bind(goods_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(domain_db_error)?;
                sqlx::query(
                    "UPDATE product_scale_codes SET sku_id=NULL \
                     WHERE tenant_id=?1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=?1 AND goods_id=?2)",
                )
                .bind(tenant_id.to_string())
                .bind(goods_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(domain_db_error)?;
                sqlx::query(
                    "UPDATE price_strategies SET sku_id=NULL \
                     WHERE tenant_id=?1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=?1 AND goods_id=?2)",
                )
                .bind(tenant_id.to_string())
                .bind(goods_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(domain_db_error)?;
                sqlx::query("UPDATE product_aliases SET goods_id=NULL WHERE tenant_id=?1 AND goods_id=?2 AND COALESCE(source,'') != 'rename'")
                    .bind(tenant_id.to_string())
                    .bind(goods_id.to_string())
                    .execute(&mut *tx).await.map_err(domain_db_error)?;
                sqlx::query("UPDATE product_partner_links SET goods_id=NULL WHERE tenant_id=?1 AND goods_id=?2")
                    .bind(tenant_id.to_string())
                    .bind(goods_id.to_string())
                    .execute(&mut *tx).await.map_err(domain_db_error)?;
            }
        }

        sqlx::query(
            "INSERT INTO idempotency_records \
             (id,tenant_id,idempotency_key,operation,reference_type,reference_id,created_at,response_json) \
             VALUES (?1,?2,?3,'goods.delete','goods',?4,CURRENT_TIMESTAMP,?5)",
        )
        .bind(Uuid::now_v7().to_string())
        .bind(tenant_id.to_string())
        .bind(idempotency_key)
        .bind(goods_id.to_string())
        .bind(Some("{}"))
        .execute(&mut *tx)
        .await
        .map_err(domain_db_error)?;

        // 写审计（走 audit_logs 旧表，与 create/merge 等方法一致）
        let op = match mode {
            GoodsDeleteMode::Physical => "goods.deleted",
            GoodsDeleteMode::Business => "goods.deactivated",
        };
        let detail_str = format!(
            r#"{{"mode":"{}","sku_count":{}}}"#,
            match mode {
                GoodsDeleteMode::Physical => "physical",
                GoodsDeleteMode::Business => "business",
            },
            sku_rows.len()
        );
        let now = chrono::Utc::now();
        sqlx::query(
            "INSERT INTO audit_logs (id,tenant_id,user_id,action,object_type,object_id,detail,created_at) \
             VALUES (?1,?2,?3,?4,'goods',?5,?6,?7)",
        )
        .bind(Uuid::now_v7().to_string())
        .bind(tenant_id.to_string())
        .bind(actor.to_string())
        .bind(op)
        .bind(goods_id.to_string())
        .bind(detail_str)
        .bind(support::timestamp(now))
        .execute(&mut *tx)
        .await
        .map_err(domain_db_error)?;

        if mode == GoodsDeleteMode::Business {
            for sku_row in &sku_rows {
                let sku_id_str = support::text(sku_row, "id")?;
                sqlx::query(
                    "INSERT INTO audit_logs (id,tenant_id,user_id,action,object_type,object_id,detail,created_at) \
                     VALUES (?1,?2,?3,'sku.deactivated','sku',?4,?5,?6)",
                )
                .bind(Uuid::now_v7().to_string())
                .bind(tenant_id.to_string())
                .bind(actor.to_string())
                .bind(sku_id_str.to_string())
                .bind(r#"{"mode":"business-delete"}"#)
                .bind(support::timestamp(now))
                .execute(&mut *tx)
                .await
                .map_err(domain_db_error)?;
            }
        }

        let delete_response = serde_json::to_string(&(
            goods_snapshot.clone(),
            sku_rows
                .iter()
                .map(map_sku)
                .collect::<Result<Vec<_>, _>>()?,
        ))
        .map_err(|error| DomainError::infrastructure(error.to_string()))?;
        save_idempotency_response_sqlite(&mut tx, tenant_id, idempotency_key, &delete_response)
            .await?;

        tx.commit().await.map_err(domain_db_error)?;

        let skus_out = sku_rows
            .into_iter()
            .map(|r| map_sku(&r))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(IdempotentGoodsWrite {
            value: (goods_snapshot, skus_out),
            replayed: false,
            response_json: None,
        })
    }
}

async fn find_binding_for_sku_pool_sqlite(
    pool: &SqlitePool,
    tenant_id: TenantId,
    sku_id: SkuId,
) -> Result<Option<ProductSkuBinding>, DomainError> {
    let row = sqlx::query(
        "SELECT product_id,created_at FROM product_sku_bindings WHERE tenant_id=?1 AND sku_id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(sku_id.to_string())
    .fetch_optional(pool)
    .await
    .map_err(domain_db_error)?;
    row.map(|row| {
        Ok(ProductSkuBinding {
            tenant_id,
            product_id: parse_id(&support::text(&row, "product_id")?)?,
            sku_id,
            created_at: support::datetime(&row, "created_at")?,
        })
    })
    .transpose()
}

async fn load_binding_for_sku_tx(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    sku_id: SkuId,
) -> Result<Option<ProductSkuBinding>, DomainError> {
    let row = sqlx::query(
        "SELECT product_id,created_at FROM product_sku_bindings WHERE tenant_id=?1 AND sku_id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(sku_id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    row.map(|row| {
        Ok(ProductSkuBinding {
            tenant_id,
            product_id: parse_id(&support::text(&row, "product_id")?)?,
            sku_id,
            created_at: support::datetime(&row, "created_at")?,
        })
    })
    .transpose()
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

pub(crate) async fn sync_goods_from_product_update_tx(
    tx: &mut sqlx::SqliteConnection,
    previous: &Product,
    product: &Product,
    sync_fields: Option<&[GoodsSyncField]>,
    actor: Option<UserId>,
    key: &str,
) -> Result<(), AppError> {
    let Some(actor) = actor else {
        return Ok(());
    };
    let Some(binding) = load_binding(tx, product.tenant_id, product.id).await? else {
        return Ok(());
    };
    // load_binding 只返回 SKU；通过 SKU 找到其物料，避免按旧商品编码猜测。
    let sku = find_sku_by_id_tx(tx, product.tenant_id, binding.sku_id)
        .await?
        .ok_or_else(|| DomainError::not_found("绑定 SKU 不存在"))?;
    let previous_goods = find_goods_by_id_tx(tx, product.tenant_id, sku.goods_id)
        .await?
        .ok_or_else(|| DomainError::not_found("绑定物料不存在"))?;
    let sync = |field| should_sync_goods_field(previous, product, sync_fields, field);
    let sync_name = sync(GoodsSyncField::Name);
    let sync_unit = sync(GoodsSyncField::Unit);
    let sync_active = sync(GoodsSyncField::Active);
    let sync_spec = sync(GoodsSyncField::Specification);
    let sync_category = sync(GoodsSyncField::Category);
    let sync_image = sync(GoodsSyncField::Image);
    let sync_purchase = sync(GoodsSyncField::ReferencePurchasePrice);
    let sync_sale = sync(GoodsSyncField::ReferenceSalePrice);
    let purchase_price = product
        .attributes
        .reference_purchase_price
        .map(Price6::from_decimal)
        .transpose()?;
    let sale_price = product
        .attributes
        .reference_sale_price
        .map(Price6::from_decimal)
        .transpose()?;
    let category_id = product.category_id;
    let specification = if sync_spec {
        Goods::normalize_spec_base(product.specification.clone())?
    } else {
        previous_goods.spec_base.clone()
    };
    let requested_unit_name = product.unit.trim();
    if sync_unit && (requested_unit_name.is_empty() || requested_unit_name.chars().count() > 20) {
        return Err(DomainError::validation("物料基准单位长度必须为 1-20 个字符").into());
    }
    let next_unit = if sync_unit
        && (previous_goods.base_unit_name != requested_unit_name
            || previous_goods.base_unit_id.is_none())
    {
        Some(resolve_product_sync_unit_sqlite(tx, product.tenant_id, requested_unit_name).await?)
    } else {
        None
    };
    if sync_active && product.active && previous_goods.merged_to_goods_id.is_some() {
        return Err(DomainError::validation("已合并物料不能重新启用").into());
    }
    if sync_active && previous_goods.active && !product.active {
        let impact = deactivation_impact_tx(
            tx,
            product.tenant_id,
            DeactivationTarget::Goods(previous_goods.id),
        )
        .await?;
        ensure_deactivation_allowed(&impact)?;
    }
    let next_name = if sync_name {
        product.name.trim().to_string()
    } else {
        previous_goods.name.clone()
    };
    let next_active = if sync_active {
        product.active
    } else {
        previous_goods.active
    };
    let unit_changed = next_unit.as_ref().is_some_and(|unit| {
        previous_goods.base_unit_id != Some(unit.id) || previous_goods.base_unit_name != unit.name
    });
    let changed = (sync_name && previous_goods.name != next_name)
        || unit_changed
        || (sync_active && previous_goods.active != next_active)
        || (sync_spec && previous_goods.spec_base != specification)
        || (sync_category && previous_goods.category_id != category_id)
        || (sync_image && previous_goods.image_url != product.image_url)
        || (sync_purchase && previous_goods.reference_purchase_price != purchase_price)
        || (sync_sale && previous_goods.reference_sale_price != sale_price);
    if !changed {
        return Ok(());
    }
    let mut next = previous_goods.clone();
    if sync_name {
        next.name = next_name;
    }
    if let Some(unit) = next_unit.as_ref().filter(|_| unit_changed) {
        next.base_unit_id = Some(unit.id);
        next.base_unit_name = unit.name.clone();
    }
    if sync_active {
        next.active = next_active;
    }
    if sync_spec {
        next.spec_base = specification;
    }
    if sync_category {
        next.category_id = category_id;
    }
    if sync_image {
        next.image_url = product.image_url.clone();
    }
    if sync_purchase {
        next.reference_purchase_price = purchase_price;
    }
    if sync_sale {
        next.reference_sale_price = sale_price;
    }
    next.updated_at = product.updated_at;
    next.validate()?;
    update_goods_sqlite(tx, &next).await?;
    if unit_changed {
        let unit = next_unit.expect("unit_changed implies a resolved unit");
        sync_base_unit_skus_sqlite(tx, &previous_goods, &unit, product.updated_at, actor, key)
            .await?;
    }
    append_goods_audit(tx, &previous_goods, &next, actor, key, next.updated_at).await?;
    Ok(())
}

async fn resolve_product_sync_unit_sqlite(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    requested_name: &str,
) -> Result<Unit, DomainError> {
    let existing = sqlx::query(
        "SELECT id,name FROM units WHERE tenant_id=?1 AND name=?2 \
         ORDER BY CASE WHEN code IS NULL THEN 1 ELSE 0 END,id LIMIT 1",
    )
    .bind(tenant_id.to_string())
    .bind(requested_name)
    .fetch_optional(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    if let Some(row) = existing {
        return Ok(Unit {
            id: parse_id(&support::text(&row, "id")?)?,
            tenant_id,
            code: None,
            name: support::text(&row, "name")?,
            active: true,
        });
    }
    let unit = Unit {
        id: UnitId::new(),
        tenant_id,
        code: None,
        name: requested_name.to_string(),
        active: true,
    };
    sqlx::query("INSERT INTO units (id,tenant_id,code,name,active) VALUES (?1,?2,NULL,?3,1)")
        .bind(unit.id.to_string())
        .bind(tenant_id.to_string())
        .bind(&unit.name)
        .execute(&mut *tx)
        .await
        .map_err(map_write_error)?;
    Ok(unit)
}

async fn sync_base_unit_skus_sqlite(
    tx: &mut sqlx::SqliteConnection,
    previous_goods: &Goods,
    new_unit: &Unit,
    updated_at: chrono::DateTime<chrono::Utc>,
    actor: UserId,
    key: &str,
) -> Result<(), DomainError> {
    // 只迁移仍使用旧基准单位且换算率为 1 的 SKU。使用旧单位但换算率非 1
    // 或已经选择独立包装单位的 SKU 保持原换算语义，不随物料改名。
    let rows = sqlx::query(
        "SELECT s.*,u.name AS unit_name FROM skus s \
         LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
         WHERE s.tenant_id=?1 AND s.goods_id=?2 AND s.conversion_rate=1000000 \
           AND ((?3 IS NOT NULL AND s.unit_id=?3) OR (?3 IS NULL AND s.unit_id IS NULL))",
    )
    .bind(previous_goods.tenant_id.to_string())
    .bind(previous_goods.id.to_string())
    .bind(previous_goods.base_unit_id.map(|id| id.to_string()))
    .fetch_all(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    let skus = rows.iter().map(map_sku).collect::<Result<Vec<_>, _>>()?;
    for previous in skus {
        let mut next = previous.clone();
        next.unit_id = Some(new_unit.id);
        next.unit_name = new_unit.name.clone();
        next.updated_at = updated_at;
        update_sku_sqlite(tx, &next).await?;
        sqlx::query(
            "UPDATE sku_units SET name=?3,updated_at=?4 \
             WHERE tenant_id=?1 AND sku_id=?2 AND is_base=1",
        )
        .bind(previous.tenant_id.to_string())
        .bind(previous.id.to_string())
        .bind(&new_unit.name)
        .bind(support::timestamp(updated_at))
        .execute(&mut *tx)
        .await
        .map_err(domain_db_error)?;
        append_sku_audit(tx, &previous, &next, actor, key, updated_at).await?;
    }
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

async fn find_goods_pool_sqlite(
    pool: &SqlitePool,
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
    .fetch_optional(pool)
    .await
    .map_err(domain_db_error)?;
    row.as_ref().map(map_goods).transpose()
}

async fn find_sku_pool_sqlite(
    pool: &SqlitePool,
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
    .fetch_optional(pool)
    .await
    .map_err(domain_db_error)?;
    row.as_ref().map(map_sku).transpose()
}

const PRODUCT_FOR_LEGACY_SQLITE: &str = "SELECT id,tenant_id,sku,name,specification,unit,base_unit_id,\
 category_id,purchase_allowed,sales_allowed,production_consumable,manufactured,unit_group_id,\
 reference_purchase_price,reference_sale_price,minimum_stock,maximum_stock,track_inventory,\
 allow_negative_stock,tax_rate,note,active,created_at,updated_at,image_url \
 FROM products WHERE tenant_id=?1 AND id=?2";

async fn find_product_by_id_tx(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    product_id: ProductId,
) -> Result<Option<Product>, DomainError> {
    let row = sqlx::query(PRODUCT_FOR_LEGACY_SQLITE)
        .bind(tenant_id.to_string())
        .bind(product_id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(domain_db_error)?;
    row.as_ref()
        .map(crate::sqlite::map_product)
        .transpose()
        .map_err(DomainError::from)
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

async fn goods_merge_impact_tx(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    source: GoodsId,
    target: GoodsId,
) -> Result<GoodsMergeImpact, DomainError> {
    let source_goods = find_goods_by_id_tx(tx, tenant_id, source)
        .await?
        .ok_or_else(|| DomainError::not_found("源物料不存在"))?;
    let target_goods = find_goods_by_id_tx(tx, tenant_id, target)
        .await?
        .ok_or_else(|| DomainError::not_found("目标物料不存在"))?;
    let source_text = source.to_string();
    let target_text = target.to_string();
    let source_sku_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM skus WHERE tenant_id=?1 AND goods_id=?2")
            .bind(tenant_id.to_string())
            .bind(&source_text)
            .fetch_one(&mut *tx)
            .await
            .map_err(domain_db_error)?;
    let active_sku_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM skus WHERE tenant_id=?1 AND goods_id=?2 AND is_enabled=1",
    )
    .bind(tenant_id.to_string())
    .bind(&source_text)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    let stock_row_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stocks st JOIN skus s ON s.tenant_id=st.tenant_id AND s.id=st.sku_id \
         WHERE st.tenant_id=?1 AND s.goods_id=?2 AND (st.qty<>0 OR st.reserved_qty<>0)",
    )
    .bind(tenant_id.to_string())
    .bind(&source_text)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    let stock_warehouse_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT st.warehouse_id) FROM stocks st \
         JOIN skus s ON s.tenant_id=st.tenant_id AND s.id=st.sku_id \
         WHERE st.tenant_id=?1 AND s.goods_id=?2 AND (st.qty<>0 OR st.reserved_qty<>0)",
    )
    .bind(tenant_id.to_string())
    .bind(&source_text)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    let external_mapping_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM external_entity_mapping \
         WHERE tenant_id=?1 AND entity_type='goods' AND target_id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(&source_text)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    let external_mapping_conflict_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM external_entity_mapping src \
         WHERE src.tenant_id=?1 AND src.entity_type='goods' AND src.target_id=?2 \
           AND EXISTS (SELECT 1 FROM external_entity_mapping dst \
                       WHERE dst.tenant_id=src.tenant_id AND dst.entity_type=src.entity_type \
                         AND dst.source_system=src.source_system AND dst.source_code=src.source_code \
                         AND dst.target_id=?3)",
    )
    .bind(tenant_id.to_string())
    .bind(&source_text)
    .bind(&target_text)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    let external_mapping_conflicts: Vec<String> = sqlx::query_scalar(
        "SELECT src.source_system || ':' || src.source_code FROM external_entity_mapping src \
         WHERE src.tenant_id=?1 AND src.entity_type='goods' AND src.target_id=?2 \
           AND EXISTS (SELECT 1 FROM external_entity_mapping dst \
                       WHERE dst.tenant_id=src.tenant_id AND dst.entity_type=src.entity_type \
                         AND dst.source_system=src.source_system AND dst.source_code=src.source_code \
                         AND dst.target_id=?3) \
         ORDER BY src.source_system,src.source_code LIMIT 50",
    )
    .bind(tenant_id.to_string())
    .bind(&source_text)
    .bind(&target_text)
    .fetch_all(&mut *tx)
    .await
    .map_err(domain_db_error)?;
    let deactivation =
        deactivation_impact_tx(tx, tenant_id, DeactivationTarget::Goods(source)).await?;
    let base_unit_compatible = source_goods.base_unit_id == target_goods.base_unit_id
        || (!source_goods.base_unit_name.trim().is_empty()
            && source_goods.base_unit_name.trim().to_lowercase()
                == target_goods.base_unit_name.trim().to_lowercase());
    Ok(GoodsMergeImpact {
        source: source_goods,
        target: target_goods,
        source_sku_count,
        active_sku_count,
        stock_row_count,
        stock_warehouse_count,
        external_mapping_count,
        external_mapping_conflict_count,
        external_mapping_conflicts,
        deactivation,
        base_unit_compatible,
    })
}

async fn goods_delete_impact_tx(
    tx: &mut sqlx::SqliteConnection,
    tenant_id: TenantId,
    goods_id: GoodsId,
) -> Result<GoodsDeleteImpact, DomainError> {
    let tenant = tenant_id.to_string();
    let goods = goods_id.to_string();

    let stock_qty_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stocks s \
         JOIN skus sk ON sk.tenant_id=s.tenant_id AND sk.id=s.sku_id \
         WHERE s.tenant_id=?1 AND sk.goods_id=?2 AND s.qty > 0",
    )
    .bind(&tenant)
    .bind(&goods)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;

    let active_reservation_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_reservations r \
         JOIN skus sk ON sk.tenant_id=r.tenant_id AND sk.id=r.sku_id \
         WHERE r.tenant_id=?1 AND sk.goods_id=?2 AND r.remaining_qty > 0",
    )
    .bind(&tenant)
    .bind(&goods)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;

    let stock_bill_detail_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_bill_details d \
         JOIN skus sk ON sk.tenant_id=d.tenant_id AND sk.id=d.sku_id \
         WHERE d.tenant_id=?1 AND sk.goods_id=?2",
    )
    .bind(&tenant)
    .bind(&goods)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;

    // 旧订单明细（purchase + sales）经 product_sku_bindings 桥接
    let legacy_order_line_rows: i64 = sqlx::query_scalar(
        "SELECT \
         (SELECT COUNT(*) FROM purchase_order_lines l \
          JOIN product_sku_bindings b ON b.product_id=l.product_id \
          JOIN skus sk ON sk.tenant_id=b.tenant_id AND sk.id=b.sku_id \
          WHERE l.tenant_id=?1 AND sk.goods_id=?2) + \
         (SELECT COUNT(*) FROM sales_order_lines l \
          JOIN product_sku_bindings b ON b.product_id=l.product_id \
          JOIN skus sk ON sk.tenant_id=b.tenant_id AND sk.id=b.sku_id \
          WHERE l.tenant_id=?1 AND sk.goods_id=?2)",
    )
    .bind(&tenant)
    .bind(&goods)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;

    let expiry_alert_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM expiry_alerts e \
         JOIN skus sk ON sk.tenant_id=e.tenant_id AND sk.id=e.sku_id \
         WHERE e.tenant_id=?1 AND sk.goods_id=?2",
    )
    .bind(&tenant)
    .bind(&goods)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;

    let bound_legacy_products: Vec<ProductId> = sqlx::query_scalar(
        "SELECT DISTINCT b.product_id FROM product_sku_bindings b \
         JOIN skus sk ON sk.tenant_id=b.tenant_id AND sk.id=b.sku_id \
         WHERE b.tenant_id=?1 AND sk.goods_id=?2 \
         ORDER BY b.product_id",
    )
    .bind(&tenant)
    .bind(&goods)
    .fetch_all(&mut *tx)
    .await
    .map_err(domain_db_error)?
    .into_iter()
    .map(|value: String| parse_id(&value))
    .collect::<Result<Vec<_>, _>>()?;

    let sku_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM skus WHERE tenant_id=?1 AND goods_id=?2")
            .bind(&tenant)
            .bind(&goods)
            .fetch_one(&mut *tx)
            .await
            .map_err(domain_db_error)?;

    // NOT NULL FK 引用：stocks/stock_reservations/stock_flows/stock_cost_flows/stock_bill_details/product_sku_bindings/expiry_alerts
    let sku_with_non_null_fk_count: i64 = if sku_count == 0 {
        0
    } else {
        sqlx::query_scalar(
            "SELECT COUNT(DISTINCT sk.id) FROM skus sk \
             WHERE sk.tenant_id=?1 AND sk.goods_id=?2 AND ( \
                 EXISTS (SELECT 1 FROM stocks s WHERE s.tenant_id=?1 AND s.sku_id=sk.id) \
                 OR EXISTS (SELECT 1 FROM stock_reservations r WHERE r.tenant_id=?1 AND r.sku_id=sk.id) \
                 OR EXISTS (SELECT 1 FROM stock_flows f WHERE f.tenant_id=?1 AND f.sku_id=sk.id) \
                 OR EXISTS (SELECT 1 FROM stock_cost_flows c WHERE c.tenant_id=?1 AND c.sku_id=sk.id) \
                 OR EXISTS (SELECT 1 FROM stock_bill_details d WHERE d.tenant_id=?1 AND d.sku_id=sk.id) \
                 OR EXISTS (SELECT 1 FROM product_sku_bindings b WHERE b.tenant_id=?1 AND b.sku_id=sk.id) \
                 OR EXISTS (SELECT 1 FROM expiry_alerts e WHERE e.tenant_id=?1 AND e.sku_id=sk.id) \
             )",
        )
        .bind(&tenant)
        .bind(&goods)
        .fetch_one(&mut *tx)
        .await
        .map_err(domain_db_error)?
    };

    let bound_legacy_product_count = bound_legacy_products.len() as i64;

    // rename 别名受不可变触发器保护，删除时无法把 goods_id 置空；必须阻断物理删除。
    let immutable_rename_alias_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM product_aliases \
         WHERE tenant_id=?1 AND goods_id=?2 AND source='rename'",
    )
    .bind(&tenant)
    .bind(&goods)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;

    // 已合并源物料通过 merged_to_goods_id 指向目标；删除目标会留下悬空合并指针。
    let merged_source_goods_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM goods WHERE tenant_id=?1 AND merged_to_goods_id=?2",
    )
    .bind(&tenant)
    .bind(&goods)
    .fetch_one(&mut *tx)
    .await
    .map_err(domain_db_error)?;

    Ok(GoodsDeleteImpact {
        stock_qty_rows,
        active_reservation_rows,
        stock_bill_detail_rows,
        legacy_order_line_rows,
        expiry_alert_rows,
        bound_legacy_products,
        bound_legacy_product_count,
        sku_count,
        sku_with_non_null_fk_count,
        immutable_rename_alias_rows,
        merged_source_goods_rows,
    })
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
