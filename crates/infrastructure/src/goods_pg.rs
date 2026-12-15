#![cfg(feature = "postgres")]

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::{
    Row,
    postgres::{PgPool, PgRow},
};
use uuid::Uuid;

use jxc_application::{
    AppError, goods_merge_response_json, goods_response_json, goods_with_sku_response_json,
    sku_response_json,
};
use jxc_domain::*;

use crate::{
    error::InfraError,
    master_data_audit_pg::{append_goods_audit, append_sku_audit, append_snapshot_audit},
    write::reserve_idempotency,
};

pub struct PgGoodsRepository {
    pool: PgPool,
}

impl PgGoodsRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl GoodsRepository for PgGoodsRepository {
    async fn create_goods(&self, goods: &Goods) -> Result<(), DomainError> {
        goods.validate()?;
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
        insert_goods_pg(&mut tx, goods).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(())
    }

    async fn create_goods_idempotent(
        &self,
        goods: &Goods,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<Goods>, DomainError> {
        goods.validate()?;
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
        let inserted = reserve_goods_key(
            &mut tx,
            goods.tenant_id,
            idempotency_key,
            "goods.create",
            "goods",
            &goods.goods_code,
        )
        .await?;
        if !inserted {
            let response =
                idempotency_response_pg(&mut tx, goods.tenant_id, idempotency_key).await?;
            let existing = find_goods_tx(&mut tx, goods.tenant_id, &goods.goods_code).await?;
            tx.commit().await.map_err(map_sqlx_error)?;
            let value = existing.ok_or_else(|| {
                DomainError::conflict("幂等键对应的首次物料已不存在，请使用新的幂等键")
            })?;
            return Ok(IdempotentGoodsWrite {
                value,
                replayed: true,
                response_json: Some(response),
            });
        }
        insert_goods_pg(&mut tx, goods).await?;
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
        save_idempotency_response_pg(&mut tx, goods.tenant_id, idempotency_key, &response_json)
            .await?;
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(IdempotentGoodsWrite {
            value: goods.clone(),
            replayed: false,
            response_json: None,
        })
    }

    async fn update_goods(&self, goods: &Goods) -> Result<(), DomainError> {
        goods.validate()?;
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
        let previous_active: bool =
            sqlx::query_scalar("SELECT active FROM goods WHERE tenant_id=$1 AND id=$2 FOR UPDATE")
                .bind(goods.tenant_id.as_uuid())
                .bind(goods.id.as_uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_sqlx_error)?
                .ok_or_else(|| DomainError::not_found("物料不存在"))?;
        if previous_active && !goods.active {
            let impact = deactivation_impact_tx(
                &mut tx,
                goods.tenant_id,
                DeactivationTarget::Goods(goods.id),
            )
            .await?;
            ensure_deactivation_allowed(&impact)?;
        }
        update_goods_pg(&mut tx, goods).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(())
    }

    async fn update_goods_idempotent(
        &self,
        goods: &Goods,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<Goods>, DomainError> {
        goods.validate()?;
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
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
                idempotency_response_pg(&mut tx, goods.tenant_id, idempotency_key).await?;
            let existing = find_goods_by_id_tx(&mut tx, goods.tenant_id, goods.id).await?;
            tx.commit().await.map_err(map_sqlx_error)?;
            let value = existing.ok_or_else(|| DomainError::not_found("物料不存在"))?;
            return Ok(IdempotentGoodsWrite {
                value,
                replayed: true,
                response_json: Some(response),
            });
        }
        sqlx::query("SELECT id FROM goods WHERE tenant_id=$1 AND id=$2 FOR UPDATE")
            .bind(goods.tenant_id.as_uuid())
            .bind(goods.id.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx_error)?
            .ok_or_else(|| DomainError::not_found("物料不存在"))?;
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
        update_goods_pg(&mut tx, goods).await?;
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
        save_idempotency_response_pg(&mut tx, goods.tenant_id, idempotency_key, &response_json)
            .await?;
        tx.commit().await.map_err(map_sqlx_error)?;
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
            r#"SELECT g.*, u.name AS base_unit_name
               FROM goods g
               LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id
               WHERE g.tenant_id=$1 AND g.id=$2"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        row.as_ref().map(map_goods).transpose()
    }

    async fn find_goods_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<Goods>, DomainError> {
        let row = sqlx::query(
            r#"SELECT g.*, u.name AS base_unit_name
               FROM goods g
               LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id
               WHERE g.tenant_id=$1 AND g.goods_code=$2"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(code.trim().to_uppercase())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        row.as_ref().map(map_goods).transpose()
    }

    async fn create_sku(&self, sku: &Sku) -> Result<(), DomainError> {
        sku.validate()?;
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
        insert_sku_pg(&mut tx, sku).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(())
    }

    async fn create_sku_idempotent(
        &self,
        sku: &Sku,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<Sku>, DomainError> {
        sku.validate()?;
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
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
            let response = idempotency_response_pg(&mut tx, sku.tenant_id, idempotency_key).await?;
            let existing = find_sku_by_code_tx(&mut tx, sku.tenant_id, &sku.sku_code).await?;
            tx.commit().await.map_err(map_sqlx_error)?;
            let value = existing.ok_or_else(|| {
                DomainError::conflict("幂等键对应的首次 SKU 已不存在，请使用新的幂等键")
            })?;
            return Ok(IdempotentGoodsWrite {
                value,
                replayed: true,
                response_json: Some(response),
            });
        }
        insert_sku_pg(&mut tx, sku).await?;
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
        save_idempotency_response_pg(&mut tx, sku.tenant_id, idempotency_key, &response_json)
            .await?;
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(IdempotentGoodsWrite {
            value: sku.clone(),
            replayed: false,
            response_json: None,
        })
    }

    async fn update_sku(&self, sku: &Sku) -> Result<(), DomainError> {
        sku.validate()?;
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
        let previous_active: bool = sqlx::query_scalar(
            "SELECT is_enabled FROM skus WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(sku.tenant_id.as_uuid())
        .bind(sku.id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx_error)?
        .ok_or_else(|| DomainError::not_found("SKU 不存在"))?;
        if previous_active && !sku.active {
            let impact =
                deactivation_impact_tx(&mut tx, sku.tenant_id, DeactivationTarget::Sku(sku.id))
                    .await?;
            ensure_deactivation_allowed(&impact)?;
        }
        update_sku_pg(&mut tx, sku).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(())
    }

    async fn update_sku_idempotent(
        &self,
        sku: &Sku,
        actor: UserId,
        idempotency_key: &str,
    ) -> Result<IdempotentGoodsWrite<Sku>, DomainError> {
        sku.validate()?;
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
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
            let response = idempotency_response_pg(&mut tx, sku.tenant_id, idempotency_key).await?;
            let existing = find_sku_by_id_tx(&mut tx, sku.tenant_id, sku.id).await?;
            tx.commit().await.map_err(map_sqlx_error)?;
            let value = existing.ok_or_else(|| DomainError::not_found("SKU 不存在"))?;
            return Ok(IdempotentGoodsWrite {
                value,
                replayed: true,
                response_json: Some(response),
            });
        }
        sqlx::query("SELECT id FROM skus WHERE tenant_id=$1 AND id=$2 FOR UPDATE")
            .bind(sku.tenant_id.as_uuid())
            .bind(sku.id.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx_error)?
            .ok_or_else(|| DomainError::not_found("SKU 不存在"))?;
        let previous = find_sku_by_id_tx(&mut tx, sku.tenant_id, sku.id)
            .await?
            .ok_or_else(|| DomainError::not_found("SKU 不存在"))?;
        if previous.active && !sku.active {
            let impact =
                deactivation_impact_tx(&mut tx, sku.tenant_id, DeactivationTarget::Sku(sku.id))
                    .await?;
            ensure_deactivation_allowed(&impact)?;
        }
        update_sku_pg(&mut tx, sku).await?;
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
        save_idempotency_response_pg(&mut tx, sku.tenant_id, idempotency_key, &response_json)
            .await?;
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(IdempotentGoodsWrite {
            value: sku.clone(),
            replayed: false,
            response_json: None,
        })
    }

    async fn find_sku(&self, tenant_id: TenantId, id: SkuId) -> Result<Option<Sku>, DomainError> {
        let row = sqlx::query(
            r#"SELECT s.*, u.name AS unit_name
               FROM skus s
               LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id
               WHERE s.tenant_id=$1 AND s.id=$2"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        row.as_ref().map(map_sku).transpose()
    }

    async fn find_sku_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<Sku>, DomainError> {
        let row = sqlx::query(
            r#"SELECT s.*, u.name AS unit_name
               FROM skus s
               LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id
               WHERE s.tenant_id=$1 AND s.sku_code=$2"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(code.trim().to_uppercase())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        row.as_ref().map(map_sku).transpose()
    }

    async fn list_skus(
        &self,
        tenant_id: TenantId,
        goods_id: Option<GoodsId>,
    ) -> Result<Vec<Sku>, DomainError> {
        let rows = if let Some(goods_id) = goods_id {
            sqlx::query(
                r#"SELECT s.*, u.name AS unit_name
                   FROM skus s
                   LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id
                   WHERE s.tenant_id=$1 AND s.goods_id=$2
                   ORDER BY s.sku_code"#,
            )
            .bind(tenant_id.as_uuid())
            .bind(goods_id.as_uuid())
            .fetch_all(&self.pool)
            .await
        } else {
            sqlx::query(
                r#"SELECT s.*, u.name AS unit_name
                   FROM skus s
                   LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id
                   WHERE s.tenant_id=$1
                   ORDER BY s.sku_code"#,
            )
            .bind(tenant_id.as_uuid())
            .fetch_all(&self.pool)
            .await
        }
        .map_err(map_sqlx_error)?;
        rows.iter().map(map_sku).collect()
    }

    async fn create_sku_unit(&self, unit: &SkuUnit) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO sku_units
             (id,tenant_id,sku_id,name,factor_to_base,is_base,active,created_at,updated_at)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)"#,
        )
        .bind(unit.id.as_uuid())
        .bind(unit.tenant_id.as_uuid())
        .bind(unit.sku_id.as_uuid())
        .bind(&unit.name)
        .bind(unit.factor_to_base.to_decimal())
        .bind(unit.is_base)
        .bind(unit.active)
        .bind(unit.created_at)
        .bind(unit.updated_at)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        Ok(())
    }

    async fn list_sku_units(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
    ) -> Result<Vec<SkuUnit>, DomainError> {
        let rows = sqlx::query(
            r#"SELECT * FROM sku_units
               WHERE tenant_id=$1 AND sku_id=$2
               ORDER BY is_base DESC,name"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(sku_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        rows.iter()
            .map(|row| {
                Ok(SkuUnit {
                    id: read_uuid(row, "id")?.into(),
                    tenant_id: read_uuid(row, "tenant_id")?.into(),
                    sku_id: read_uuid(row, "sku_id")?.into(),
                    name: read_string(row, "name")?,
                    factor_to_base: Rate6::from_decimal(read_decimal(row, "factor_to_base")?)?,
                    is_base: read_bool(row, "is_base")?,
                    active: read_bool(row, "active")?,
                    created_at: read_datetime(row, "created_at")?,
                    updated_at: read_datetime(row, "updated_at")?,
                })
            })
            .collect()
    }

    async fn list_goods(&self, tenant_id: TenantId) -> Result<Vec<Goods>, DomainError> {
        let rows = sqlx::query(
            "SELECT g.*, u.name AS base_unit_name FROM goods g \
             LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
             WHERE g.tenant_id=$1 ORDER BY g.goods_code, g.id",
        )
        .bind(tenant_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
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
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM goods g WHERE g.tenant_id=$1 \
             AND ($2='' OR position($2 in lower(g.goods_code))>0 OR position($2 in lower(g.name))>0 OR position($2 in lower(COALESCE(g.spec_base,'')))>0) \
             AND ($3::boolean IS NULL OR g.active=$3)",
        )
        .bind(tenant_id.as_uuid())
        .bind(&keyword)
        .bind(active)
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        let rows = sqlx::query(
            "SELECT g.*, u.name AS base_unit_name FROM goods g \
             LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
             WHERE g.tenant_id=$1 \
             AND ($2='' OR position($2 in lower(g.goods_code))>0 OR position($2 in lower(g.name))>0 OR position($2 in lower(COALESCE(g.spec_base,'')))>0) \
             AND ($3::boolean IS NULL OR g.active=$3) \
             ORDER BY g.active DESC,g.goods_code LIMIT $4 OFFSET $5",
        )
        .bind(tenant_id.as_uuid())
        .bind(&keyword)
        .bind(active)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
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
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
        insert_goods_pg(&mut tx, goods).await?;
        insert_sku_pg(&mut tx, sku).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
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
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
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
                idempotency_response_pg(&mut tx, goods.tenant_id, idempotency_key).await?;
            let existing_goods = find_goods_tx(&mut tx, goods.tenant_id, &goods.goods_code).await?;
            let existing_sku = find_sku_by_code_tx(&mut tx, goods.tenant_id, &sku.sku_code).await?;
            tx.commit().await.map_err(map_sqlx_error)?;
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
        insert_goods_pg(&mut tx, goods).await?;
        insert_sku_pg(&mut tx, sku).await?;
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
        save_idempotency_response_pg(&mut tx, goods.tenant_id, idempotency_key, &response_json)
            .await?;
        tx.commit().await.map_err(map_sqlx_error)?;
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
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
        let impact = deactivation_impact_tx(&mut tx, tenant_id, target).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(impact)
    }

    async fn goods_merge_impact(
        &self,
        tenant_id: TenantId,
        source: GoodsId,
        target: GoodsId,
    ) -> Result<GoodsMergeImpact, DomainError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .await
            .map_err(map_sqlx_error)?;
        let impact = goods_merge_impact_tx(&mut tx, tenant_id, source, target).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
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
            .begin_with("BEGIN ISOLATION LEVEL SERIALIZABLE")
            .await
            .map_err(map_sqlx_error)?;
        lock_goods_for_merge_pg(&mut tx, tenant_id, source, "源物料不存在").await?;
        lock_goods_for_merge_pg(&mut tx, tenant_id, target, "目标物料不存在").await?;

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
            let response = idempotency_response_pg(&mut tx, tenant_id, idempotency_key).await?;
            let value = serde_json::from_str::<jxc_contracts::GoodsMergeResultDto>(&response)
                .map_err(|error| {
                    DomainError::infrastructure(format!("幂等响应快照损坏: {error}"))
                })?;
            let source_goods = find_goods_by_id_tx(&mut tx, tenant_id, source)
                .await?
                .ok_or_else(|| DomainError::not_found("源物料不存在"))?;
            let target_goods = find_goods_by_id_tx(&mut tx, tenant_id, target)
                .await?
                .ok_or_else(|| DomainError::not_found("目标物料不存在"))?;
            tx.commit().await.map_err(map_sqlx_error)?;
            return Ok(IdempotentGoodsWrite {
                value: GoodsMergeResult {
                    source: source_goods,
                    target: target_goods,
                    moved_sku_count: value.moved_sku_count,
                    moved_external_mapping_count: value.moved_external_mapping_count,
                },
                replayed: true,
                response_json: Some(response),
            });
        }

        lock_merge_references_pg(&mut tx, tenant_id, source).await?;
        let impact = goods_merge_impact_tx(&mut tx, tenant_id, source, target).await?;
        if !impact.allowed() {
            return Err(DomainError::conflict(impact.blockers().join("；")));
        }
        let now = chrono::Utc::now();
        let moved_skus = sqlx::query(
            "SELECT s.*, u.name AS unit_name FROM skus s \
             LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
             WHERE s.tenant_id=$1 AND s.goods_id=$2 ORDER BY s.id",
        )
        .bind(tenant_id.as_uuid())
        .bind(source.as_uuid())
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sqlx_error)?
        .iter()
        .map(map_sku)
        .collect::<Result<Vec<_>, _>>()?;
        let moved_sku_count = sqlx::query(
            "UPDATE skus SET goods_id=$3,updated_at=$4 \
             WHERE tenant_id=$1 AND goods_id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(source.as_uuid())
        .bind(target.as_uuid())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?
        .rows_affected() as i64;
        let moved_external_mapping_count = sqlx::query(
            "UPDATE external_entity_mapping src SET target_id=$3 \
             WHERE src.tenant_id=$1 AND src.entity_type='goods' AND src.target_id=$2 \
               AND NOT EXISTS (SELECT 1 FROM external_entity_mapping dst \
                    WHERE dst.tenant_id=src.tenant_id \
                      AND dst.entity_type=src.entity_type \
                      AND dst.source_system=src.source_system \
                      AND dst.source_code=src.source_code \
                      AND dst.target_id=$3)",
        )
        .bind(tenant_id.as_uuid())
        .bind(source.as_uuid())
        .bind(target.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?
        .rows_affected() as i64;

        let previous_source = impact.source;
        let mut source_goods = previous_source.clone();
        source_goods.merge_into(target)?;
        update_goods_pg(&mut tx, &source_goods).await?;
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
            "INSERT INTO audit_logs \
               (id,tenant_id,user_id,action,object_type,object_id,detail,created_at) \
             VALUES ($1,$2,$3,'goods.merged','goods',$4,$5::jsonb,$6)",
        )
        .bind(Uuid::now_v7())
        .bind(tenant_id.as_uuid())
        .bind(actor.as_uuid())
        .bind(source.to_string())
        .bind(detail.to_string())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;

        let result = GoodsMergeResult {
            source: source_goods,
            target: target_goods,
            moved_sku_count,
            moved_external_mapping_count,
        };
        let response_json = goods_merge_response_json(&result).map_err(domain_app_error)?;
        save_idempotency_response_pg(&mut tx, tenant_id, idempotency_key, &response_json).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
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
             JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id AND g.active=TRUE \
             LEFT JOIN product_barcodes pb ON pb.tenant_id=s.tenant_id AND pb.sku_id=s.id \
                AND pb.active=TRUE \
                AND (pb.valid_from IS NULL OR pb.valid_from <= CURRENT_DATE) \
                AND (pb.valid_to IS NULL OR pb.valid_to >= CURRENT_DATE) \
             WHERE s.tenant_id=$1 AND s.is_enabled=TRUE \
               AND (s.barcode=$2 OR s.sku_code=$2 OR pb.code_value=$2 \
                    OR EXISTS (SELECT 1 FROM product_sku_bindings b \
                               JOIN products p ON p.tenant_id=b.tenant_id AND p.id=b.product_id \
                               WHERE b.tenant_id=s.tenant_id AND b.sku_id=s.id AND p.sku=$2)) \
             ORDER BY s.id LIMIT 100",
        )
        .bind(tenant_id.as_uuid())
        .bind(code)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        let mut matches = Vec::new();
        for row in rows {
            let sku_id: Uuid = row.try_get("sku_id").map_err(map_sqlx_error)?;
            let Some(sku) =
                find_sku_by_id_pool_pg(&self.pool, tenant_id, SkuId::from(sku_id)).await?
            else {
                continue;
            };
            let Some(goods) = find_goods_by_id_pool_pg(&self.pool, tenant_id, sku.goods_id).await?
            else {
                continue;
            };
            if !goods.active {
                continue;
            }
            let product = sqlx::query(
                "SELECT p.id,p.sku FROM product_sku_bindings b \
                 JOIN products p ON p.tenant_id=b.tenant_id AND p.id=b.product_id \
                 WHERE b.tenant_id=$1 AND b.sku_id=$2 ORDER BY p.sku LIMIT 1",
            )
            .bind(tenant_id.as_uuid())
            .bind(sku.id.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx_error)?;
            let (product_id, product_code) = product
                .map(|row| {
                    Ok::<_, DomainError>((
                        Some(ProductId::from(read_uuid(&row, "id")?)),
                        Some(read_string(&row, "sku")?),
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
        let unbound_rows = sqlx::query(
            "SELECT p.id,p.sku FROM products p WHERE p.tenant_id=$1 AND p.active=TRUE \
               AND (p.sku=$2 OR EXISTS (SELECT 1 FROM product_barcodes pb \
                    WHERE pb.tenant_id=p.tenant_id AND pb.product_id=p.id AND pb.code_value=$2 \
                      AND pb.active=TRUE \
                      AND (pb.valid_from IS NULL OR pb.valid_from <= CURRENT_DATE) \
                      AND (pb.valid_to IS NULL OR pb.valid_to >= CURRENT_DATE))) \
               AND NOT EXISTS (SELECT 1 FROM product_sku_bindings b \
                    WHERE b.tenant_id=p.tenant_id AND b.product_id=p.id) \
             ORDER BY p.sku LIMIT 20",
        )
        .bind(tenant_id.as_uuid())
        .bind(code)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        let unbound_products = unbound_rows
            .iter()
            .map(|row| {
                Ok((
                    ProductId::from(read_uuid(row, "id")?),
                    read_string(row, "sku")?,
                ))
            })
            .collect::<Result<Vec<_>, DomainError>>()?;
        Ok(SkuScanLookup {
            matches,
            unbound_products,
        })
    }

    async fn find_binding_for_sku(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
    ) -> Result<Option<ProductSkuBinding>, DomainError> {
        let row = sqlx::query(
            "SELECT product_id,created_at FROM product_sku_bindings WHERE tenant_id=$1 AND sku_id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(sku_id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        row.map(|row| {
            Ok(ProductSkuBinding {
                tenant_id,
                product_id: read_uuid(&row, "product_id")?.into(),
                sku_id,
                created_at: read_datetime(&row, "created_at")?,
            })
        })
        .transpose()
    }

    async fn find_binding_for_product(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<Option<ProductSkuBinding>, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
        let binding = load_binding(&mut tx, tenant_id, product_id).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(binding)
    }

    async fn detach_product_from_goods(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
    ) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
        // 只清除当前旧商品自有的共享关联。rename 别名受不可更新触发器保护，
        // 其 goods_id 保留；其余行在解绑后继续由旧 product_id 链路使用。
        for sql in [
            "DELETE FROM product_sku_bindings WHERE tenant_id=$1 AND product_id=$2",
            "UPDATE product_aliases SET goods_id=NULL WHERE tenant_id=$1 AND owner_id=$2 AND COALESCE(source,'') <> 'rename'",
            "UPDATE product_barcodes SET sku_id=NULL WHERE tenant_id=$1 AND product_id=$2",
            "UPDATE product_partner_links SET goods_id=NULL WHERE tenant_id=$1 AND product_id=$2",
            "UPDATE product_scale_codes SET sku_id=NULL WHERE tenant_id=$1 AND product_id=$2",
            "UPDATE price_strategies SET sku_id=NULL WHERE tenant_id=$1 AND product_id=$2",
        ] {
            sqlx::query(sql)
                .bind(tenant_id.as_uuid())
                .bind(product_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
        }
        tx.commit().await.map_err(map_sqlx_error)?;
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
        let ids: Vec<Uuid> = product_ids.iter().map(|id| id.as_uuid()).collect();
        let rows = sqlx::query(
            "SELECT b.product_id,g.id AS goods_id,g.name,g.spec_base,g.category_id,\
                    g.base_unit_id,COALESCE(u.name,g.name) AS base_unit_name,g.active \
             FROM product_sku_bindings b \
             JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
             JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id \
             LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
             WHERE b.tenant_id=$1 AND b.product_id=ANY($2)",
        )
        .bind(tenant_id.as_uuid())
        .bind(&ids)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        rows.iter()
            .map(|row| {
                Ok(OldProductGoodsSummary {
                    product_id: read_uuid(row, "product_id")?.into(),
                    goods_id: read_uuid(row, "goods_id")?.into(),
                    name: read_string(row, "name")?,
                    spec_base: read_optional_string(row, "spec_base")?,
                    category_id: read_optional_uuid(row, "category_id")?.map(CategoryId::from),
                    base_unit_id: read_optional_uuid(row, "base_unit_id")?.map(UnitId::from),
                    base_unit_name: read_string(row, "base_unit_name")?,
                    active: read_bool(row, "active")?,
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
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
        let inserted = reserve_goods_key(
            &mut tx,
            tenant_id,
            idempotency_key,
            "goods.ensure_legacy_product",
            "sku",
            &sku_id.to_string(),
        )
        .await?;
        if let Some(existing) = load_binding_for_sku_pg(&mut tx, tenant_id, sku_id).await? {
            tx.commit().await.map_err(map_sqlx_error)?;
            return Ok(existing);
        }
        if !inserted {
            return Err(DomainError::conflict(
                "幂等键对应的首次旧商品绑定已不存在，请使用新的幂等键重试",
            ));
        }
        let row = sqlx::query(
            "SELECT s.sku_code,s.package_spec,\
                    COALESCE(u.name,base_u.name) AS unit_name,\
                    g.name AS goods_name,g.spec_base,g.category_id,g.image_url,\
                    g.purchase_allowed,g.sales_allowed,g.production_consumable,g.manufactured,\
                    g.track_inventory,g.allow_negative_stock \
             FROM skus s JOIN goods g ON g.tenant_id=s.tenant_id AND g.id=s.goods_id \
             LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
             LEFT JOIN units base_u ON base_u.tenant_id=g.tenant_id AND base_u.id=g.base_unit_id \
             WHERE s.tenant_id=$1 AND s.id=$2 FOR UPDATE OF s,g",
        )
        .bind(tenant_id.as_uuid())
        .bind(sku_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx_error)?
        .ok_or_else(|| DomainError::not_found("SKU 不存在"))?;
        // 等待 SKU/物料行锁期间，另一请求可能已完成绑定；锁后必须复查。
        if let Some(existing) = load_binding_for_sku_pg(&mut tx, tenant_id, sku_id).await? {
            tx.commit().await.map_err(map_sqlx_error)?;
            return Ok(existing);
        }
        let code = read_string(&row, "sku_code")?;
        let name = read_string(&row, "goods_name")?;
        let spec = read_optional_string(&row, "package_spec")?
            .or_else(|| read_optional_string(&row, "spec_base").ok().flatten());
        let unit_name = read_optional_string(&row, "unit_name")?
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| DomainError::validation("SKU 缺少交易单位，无法建立旧商品资料"))?;
        let mut product = Product::new_with_category(
            tenant_id,
            code.clone(),
            name,
            spec,
            unit_name,
            read_optional_uuid(&row, "category_id")?.map(CategoryId::from),
        )?;
        product.image_url =
            read_optional_string(&row, "image_url")?.filter(|url| url.trim().len() <= 4_000_000);
        product.attributes.purchase_allowed = read_bool(&row, "purchase_allowed")?;
        product.attributes.sales_allowed = read_bool(&row, "sales_allowed")?;
        product.attributes.production_consumable = read_bool(&row, "production_consumable")?;
        product.attributes.manufactured = read_bool(&row, "manufactured")?;
        product.attributes.track_inventory = read_bool(&row, "track_inventory")?;
        product.attributes.allow_negative_stock = read_bool(&row, "allow_negative_stock")?;
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO products \
             (id,tenant_id,sku,name,specification,unit,base_unit_id,category_id,purchase_allowed,\
              sales_allowed,production_consumable,manufactured,track_inventory,allow_negative_stock,\
              active,created_at,updated_at,image_url) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,TRUE,$15,$15,$16)",
        )
        .bind(product.id.as_uuid())
        .bind(tenant_id.as_uuid())
        .bind(&product.sku)
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(product.base_unit_id.as_uuid())
        .bind(product.category_id.map(|id| id.as_uuid()))
        .bind(product.attributes.purchase_allowed)
        .bind(product.attributes.sales_allowed)
        .bind(product.attributes.production_consumable)
        .bind(product.attributes.manufactured)
        .bind(product.attributes.track_inventory)
        .bind(product.attributes.allow_negative_stock)
        .bind(now)
        .bind(&product.image_url)
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            if error.as_database_error().is_some_and(|value| value.is_unique_violation()) {
                DomainError::conflict(format!(
                    "旧商品编码 {code} 已存在；请到“商品关联”选择已有 SKU 绑定，系统不会自动合并"
                ))
            } else {
                map_sqlx_error(error)
            }
        })?;
        sqlx::query(
            "INSERT INTO product_units \
             (id,tenant_id,product_id,name,factor_to_base,is_base,active,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,1,TRUE,TRUE,$5,$5)",
        )
        .bind(product.base_unit_id.as_uuid())
        .bind(tenant_id.as_uuid())
        .bind(product.id.as_uuid())
        .bind(&product.unit)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        let binding = ProductSkuBinding {
            tenant_id,
            product_id: product.id,
            sku_id,
            created_at: now,
        };
        sqlx::query(
            "INSERT INTO product_sku_bindings (tenant_id,product_id,sku_id,created_at) \
             VALUES ($1,$2,$3,$4)",
        )
        .bind(tenant_id.as_uuid())
        .bind(product.id.as_uuid())
        .bind(sku_id.as_uuid())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        backfill_product_links(&mut tx, tenant_id, product.id, sku_id).await?;
        sqlx::query(
            "INSERT INTO audit_logs (id,tenant_id,user_id,action,object_type,object_id,detail,created_at) \
             VALUES ($1,$2,$3,'goods.legacy_product_ensured','sku',$4,$5::jsonb,$6)",
        )
        .bind(Uuid::now_v7())
        .bind(tenant_id.as_uuid())
        .bind(actor.as_uuid())
        .bind(sku_id.to_string())
        .bind(serde_json::json!({"product_id": product.id.to_string(), "product_code": product.sku}).to_string())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        tx.commit().await.map_err(map_sqlx_error)?;
        Ok(binding)
    }

    async fn bind_product_sku(
        &self,
        tenant_id: TenantId,
        product_id: ProductId,
        sku_id: SkuId,
        created_at: DateTime<Utc>,
    ) -> Result<ProductSkuBinding, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
        let product_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM products WHERE tenant_id=$1 AND id=$2)",
        )
        .bind(tenant_id.as_uuid())
        .bind(product_id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        if !product_exists {
            return Err(DomainError::not_found("旧商品不存在"));
        }
        let sku_exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM skus WHERE tenant_id=$1 AND id=$2)")
                .bind(tenant_id.as_uuid())
                .bind(sku_id.as_uuid())
                .fetch_one(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
        if !sku_exists {
            return Err(DomainError::not_found("SKU 不存在"));
        }
        sqlx::query(
            "INSERT INTO product_sku_bindings (tenant_id,product_id,sku_id,created_at) \
             VALUES ($1,$2,$3,$4) \
             ON CONFLICT(tenant_id,product_id) DO UPDATE SET \
               sku_id=EXCLUDED.sku_id,created_at=EXCLUDED.created_at",
        )
        .bind(tenant_id.as_uuid())
        .bind(product_id.as_uuid())
        .bind(sku_id.as_uuid())
        .bind(created_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        backfill_product_links(&mut tx, tenant_id, product_id, sku_id).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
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
        created_at: DateTime<Utc>,
    ) -> Result<ProductSkuBinding, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
        if let Some(existing) = load_binding(&mut tx, tenant_id, product_id).await? {
            tx.commit().await.map_err(map_sqlx_error)?;
            return Ok(existing);
        }
        let row = sqlx::query(
            "SELECT sku,name,specification,unit,category_id,image_url,purchase_allowed,sales_allowed,production_consumable,manufactured,track_inventory,allow_negative_stock FROM products WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(tenant_id.as_uuid())
        .bind(product_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx_error)?
        .ok_or_else(|| DomainError::not_found("旧商品不存在"))?;
        // 商品行锁等待期间可能已有其他请求完成初始化，锁后必须再次检查。
        if let Some(existing) = load_binding(&mut tx, tenant_id, product_id).await? {
            tx.commit().await.map_err(map_sqlx_error)?;
            return Ok(existing);
        }
        let code = read_string(&row, "sku")?;
        let name = read_string(&row, "name")?;
        let spec = read_optional_string(&row, "specification")?;
        let unit_name = read_string(&row, "unit")?;
        let category_id = read_optional_uuid(&row, "category_id")?.map(Into::into);
        let image_url =
            read_optional_string(&row, "image_url")?.filter(|url| url.trim().len() <= 4_000_000);
        let flags = GoodsFlags {
            purchase_allowed: read_bool(&row, "purchase_allowed")?,
            sales_allowed: read_bool(&row, "sales_allowed")?,
            production_consumable: read_bool(&row, "production_consumable")?,
            manufactured: read_bool(&row, "manufactured")?,
            track_inventory: read_bool(&row, "track_inventory")?,
            allow_negative_stock: read_bool(&row, "allow_negative_stock")?,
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
        let unit_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM units WHERE tenant_id=$1 AND name=$2 ORDER BY CASE WHEN code IS NULL THEN 1 ELSE 0 END, id LIMIT 1",
        )
        .bind(tenant_id.as_uuid())
        .bind(&unit_name)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        let unit_id = match unit_id {
            Some(id) => id,
            None => {
                let id = UnitId::new();
                sqlx::query(
                    "INSERT INTO units (id,tenant_id,code,name,active) VALUES ($1,$2,NULL,$3,TRUE)",
                )
                .bind(id.as_uuid())
                .bind(tenant_id.as_uuid())
                .bind(&unit_name)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
                id.as_uuid()
            }
        };
        sqlx::query(
            "INSERT INTO goods (id,tenant_id,category_id,goods_code,name,spec_base,image_url,base_unit_id,purchase_allowed,sales_allowed,production_consumable,manufactured,track_inventory,allow_negative_stock,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)",
        )
        .bind(goods.id.as_uuid())
        .bind(tenant_id.as_uuid())
        .bind(goods.category_id.map(|id| id.as_uuid()))
        .bind(&goods.goods_code)
        .bind(&goods.name)
        .bind(&goods.spec_base)
        .bind(image_url)
        .bind(unit_id)
        .bind(goods.flags.purchase_allowed)
        .bind(goods.flags.sales_allowed)
        .bind(goods.flags.production_consumable)
        .bind(goods.flags.manufactured)
        .bind(goods.flags.track_inventory)
        .bind(goods.flags.allow_negative_stock)
        .bind(created_at)
        .bind(created_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        sqlx::query(
            "INSERT INTO skus (id,tenant_id,goods_id,sku_code,unit_id,conversion_rate,is_enabled,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,1,TRUE,$6,$7)",
        )
        .bind(sku.id.as_uuid())
        .bind(tenant_id.as_uuid())
        .bind(goods.id.as_uuid())
        .bind(&sku.sku_code)
        .bind(unit_id)
        .bind(created_at)
        .bind(created_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        sqlx::query(
            "INSERT INTO sku_units (id,tenant_id,sku_id,name,factor_to_base,is_base,active,created_at,updated_at) VALUES ($1,$2,$3,$4,1,TRUE,TRUE,$5,$6)",
        )
        .bind(SkuUnitId::new().as_uuid())
        .bind(tenant_id.as_uuid())
        .bind(sku.id.as_uuid())
        .bind(&sku.unit_name)
        .bind(created_at)
        .bind(created_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        sqlx::query(
            "INSERT INTO product_sku_bindings (tenant_id,product_id,sku_id,created_at) VALUES ($1,$2,$3,$4)",
        )
        .bind(tenant_id.as_uuid())
        .bind(product_id.as_uuid())
        .bind(sku.id.as_uuid())
        .bind(created_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        backfill_product_links(&mut tx, tenant_id, product_id, sku.id).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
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
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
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
                     WHERE tenant_id=$1 AND idempotency_key=$2",
                )
                .bind(product.tenant_id.as_uuid())
                .bind(idempotency_key)
                .fetch_one(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
            if operation != "product.create_shared" || reference_type != "product" {
                return Err(DomainError::conflict("幂等键已用于其他操作或对象"));
            }
            let existing_id = ProductId::from(
                Uuid::parse_str(&reference_id)
                    .map_err(|_| DomainError::infrastructure("幂等记录的商品 ID 无效"))?,
            );
            let existing = find_product_by_id_tx(&mut tx, product.tenant_id, existing_id).await?;
            tx.commit().await.map_err(map_sqlx_error)?;
            return existing.ok_or_else(|| {
                DomainError::conflict("幂等键对应的首次商品已不存在，请使用新的幂等键")
            });
        }
        let unit_id = resolve_product_sync_unit_pg(&mut tx, product.tenant_id, &product.unit)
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
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25)",
        )
        .bind(product.id.as_uuid())
        .bind(product.tenant_id.as_uuid())
        .bind(&product.sku)
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(product.base_unit_id.as_uuid())
        .bind(product.category_id.map(|id| id.as_uuid()))
        .bind(product.attributes.purchase_allowed)
        .bind(product.attributes.sales_allowed)
        .bind(product.attributes.production_consumable)
        .bind(product.attributes.manufactured)
        .bind(product.attributes.unit_group_id.map(|id| id.as_uuid()))
        .bind(product.attributes.reference_purchase_price)
        .bind(product.attributes.reference_sale_price)
        .bind(product.attributes.minimum_stock)
        .bind(product.attributes.maximum_stock)
        .bind(product.attributes.track_inventory)
        .bind(product.attributes.allow_negative_stock)
        .bind(product.attributes.tax_rate)
        .bind(&product.attributes.note)
        .bind(product.active)
        .bind(product.created_at)
        .bind(product.updated_at)
        .bind(&product.image_url)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        sqlx::query(
            "INSERT INTO product_units (id,tenant_id,product_id,name,factor_to_base,is_base,active,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,1,TRUE,TRUE,$5,$6)",
        )
        .bind(product.base_unit_id.as_uuid())
        .bind(product.tenant_id.as_uuid())
        .bind(product.id.as_uuid())
        .bind(&product.unit)
        .bind(product.created_at)
        .bind(product.updated_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        insert_goods_pg(&mut tx, &goods).await?;
        insert_sku_pg(&mut tx, &sku).await?;
        sqlx::query(
            "INSERT INTO sku_units (id,tenant_id,sku_id,name,factor_to_base,is_base,active,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,1,TRUE,TRUE,$5,$6)",
        )
        .bind(SkuUnitId::new().as_uuid())
        .bind(product.tenant_id.as_uuid())
        .bind(sku.id.as_uuid())
        .bind(&product.unit)
        .bind(product.created_at)
        .bind(product.updated_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        sqlx::query(
            "INSERT INTO product_sku_bindings (tenant_id,product_id,sku_id,created_at) VALUES ($1,$2,$3,$4)",
        )
        .bind(product.tenant_id.as_uuid())
        .bind(product.id.as_uuid())
        .bind(sku.id.as_uuid())
        .bind(product.created_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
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
        tx.commit().await.map_err(map_sqlx_error)?;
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
        crate::master_data_audit_pg::list(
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
             WHERE tenant_id=$1 ORDER BY product_id",
        )
        .bind(tenant_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        rows.iter()
            .map(|row| {
                Ok(ProductSkuBinding {
                    tenant_id,
                    product_id: read_uuid(row, "product_id")?.into(),
                    sku_id: read_uuid(row, "sku_id")?.into(),
                    created_at: read_datetime(row, "created_at")?,
                })
            })
            .collect()
    }

    async fn delete_impact(
        &self,
        tenant_id: TenantId,
        goods_id: GoodsId,
    ) -> Result<GoodsDeleteImpact, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;
        let impact = goods_delete_impact_pg_tx(&mut tx, tenant_id, goods_id).await?;
        tx.commit().await.map_err(map_sqlx_error)?;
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
        let mut tx = self.pool.begin().await.map_err(map_sqlx_error)?;

        let existing = sqlx::query(
            "SELECT response_json FROM idempotency_records \
             WHERE tenant_id=$1 AND idempotency_key=$2 AND operation='goods.delete'",
        )
        .bind(tenant_id.as_uuid())
        .bind(idempotency_key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;

        if let Some(row) = &existing {
            let response_json: Option<String> =
                row.try_get("response_json").map_err(map_sqlx_error)?;
            if let Some(value) = response_json.filter(|value| !value.is_empty() && value != "{}") {
                let value: (Goods, Vec<Sku>) = serde_json::from_str(&value)
                    .map_err(|error| DomainError::infrastructure(error.to_string()))?;
                tx.commit().await.map_err(map_sqlx_error)?;
                return Ok(IdempotentGoodsWrite {
                    value,
                    replayed: true,
                    response_json: None,
                });
            }
        }

        let goods_row = sqlx::query(
            "SELECT g.*, u.name AS base_unit_name FROM goods g \
             LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
             WHERE g.tenant_id=$1 AND g.id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(goods_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx_error)?
        .ok_or_else(|| DomainError::not_found("物料不存在"))?;

        let merged_to_goods_id: Option<uuid::Uuid> = goods_row
            .try_get("merged_to_goods_id")
            .map_err(map_sqlx_error)?;
        let goods_snapshot = map_goods(&goods_row)?;

        if existing.is_some() {
            let skus = sqlx::query(
                "SELECT s.id,s.tenant_id,s.goods_id,s.sku_code,s.conversion_rate,s.barcode,s.is_enabled,s.package_spec,s.unit_id,s.created_at,s.updated_at, u.name AS unit_name \
                 FROM skus s LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
                 WHERE s.tenant_id=$1 AND s.goods_id=$2 ORDER BY s.id",
            )
            .bind(tenant_id.as_uuid())
            .bind(goods_id.as_uuid())
            .fetch_all(&mut *tx)
            .await
            .map_err(map_sqlx_error)?
            .into_iter()
            .map(|r| map_sku(&r))
            .collect::<Result<Vec<_>, _>>()?;
            tx.commit().await.map_err(map_sqlx_error)?;
            return Ok(IdempotentGoodsWrite {
                value: (goods_snapshot, skus),
                replayed: true,
                response_json: None,
            });
        }

        if merged_to_goods_id.is_some() {
            return Err(DomainError::conflict(
                "物料已合并到另一物料，不能单独删除；请先处理合并关系",
            ));
        }

        // product_sku_bindings 在 Physical/Business 分支里自动清理（宿主删除 = bridge 自然解除）

        let sku_rows = sqlx::query(
            "SELECT s.id,s.tenant_id,s.goods_id,s.sku_code,s.conversion_rate,s.barcode,is_enabled,s.package_spec,s.unit_id,s.created_at,s.updated_at, u.name AS unit_name \
             FROM skus s LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
             WHERE s.tenant_id=$1 AND s.goods_id=$2 ORDER BY s.id",
        )
        .bind(tenant_id.as_uuid())
        .bind(goods_id.as_uuid())
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;

        match mode {
            GoodsDeleteMode::Physical => {
                let impact = goods_delete_impact_pg_tx(&mut tx, tenant_id, goods_id).await?;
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
                // 先清 bridge
                sqlx::query(
                    "DELETE FROM product_sku_bindings \
                     WHERE tenant_id=$1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=$1 AND goods_id=$2)",
                )
                .bind(tenant_id.as_uuid())
                .bind(goods_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
                // 置空可空 FK — 全部子查询
                sqlx::query(
                    "UPDATE product_barcodes SET sku_id=NULL \
                     WHERE tenant_id=$1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=$1 AND goods_id=$2)",
                )
                .bind(tenant_id.as_uuid())
                .bind(goods_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
                sqlx::query(
                    "UPDATE product_scale_codes SET sku_id=NULL \
                     WHERE tenant_id=$1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=$1 AND goods_id=$2)",
                )
                .bind(tenant_id.as_uuid())
                .bind(goods_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
                sqlx::query(
                    "UPDATE price_strategies SET sku_id=NULL \
                     WHERE tenant_id=$1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=$1 AND goods_id=$2)",
                )
                .bind(tenant_id.as_uuid())
                .bind(goods_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
                sqlx::query(
                    "UPDATE product_aliases SET goods_id=NULL WHERE tenant_id=$1 AND goods_id=$2 AND COALESCE(source,'') != 'rename'",
                )
                .bind(tenant_id.as_uuid())
                .bind(goods_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
                sqlx::query(
                    "UPDATE product_partner_links SET goods_id=NULL WHERE tenant_id=$1 AND goods_id=$2",
                )
                .bind(tenant_id.as_uuid())
                .bind(goods_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
                sqlx::query(
                    "DELETE FROM external_entity_mapping WHERE tenant_id=$1 AND entity_type='goods' AND target_id=$2",
                )
                .bind(tenant_id.as_uuid())
                .bind(goods_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
                sqlx::query(
                    "DELETE FROM external_entity_mapping WHERE tenant_id=$1 AND entity_type='sku' \
                     AND target_id IN (SELECT id FROM skus WHERE tenant_id=$1 AND goods_id=$2)",
                )
                .bind(tenant_id.as_uuid())
                .bind(goods_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
                sqlx::query("DELETE FROM skus WHERE tenant_id=$1 AND goods_id=$2")
                    .bind(tenant_id.as_uuid())
                    .bind(goods_id.as_uuid())
                    .execute(&mut *tx)
                    .await
                    .map_err(map_sqlx_error)?;
                sqlx::query("DELETE FROM goods WHERE tenant_id=$1 AND id=$2")
                    .bind(tenant_id.as_uuid())
                    .bind(goods_id.as_uuid())
                    .execute(&mut *tx)
                    .await
                    .map_err(map_sqlx_error)?;
            }
            GoodsDeleteMode::Business => {
                // 先清 bridge，再停用 goods + skus
                sqlx::query(
                    "DELETE FROM product_sku_bindings \
                     WHERE tenant_id=$1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=$1 AND goods_id=$2)",
                )
                .bind(tenant_id.as_uuid())
                .bind(goods_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
                sqlx::query("UPDATE goods SET active=false, updated_at=CURRENT_TIMESTAMP WHERE tenant_id=$1 AND id=$2")
                    .bind(tenant_id.as_uuid())
                    .bind(goods_id.as_uuid())
                    .execute(&mut *tx).await.map_err(map_sqlx_error)?;
                sqlx::query("UPDATE skus SET is_enabled=false, updated_at=CURRENT_TIMESTAMP WHERE tenant_id=$1 AND goods_id=$2")
                    .bind(tenant_id.as_uuid())
                    .bind(goods_id.as_uuid())
                    .execute(&mut *tx).await.map_err(map_sqlx_error)?;
                sqlx::query(
                    "UPDATE product_barcodes SET sku_id=NULL \
                     WHERE tenant_id=$1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=$1 AND goods_id=$2)",
                )
                .bind(tenant_id.as_uuid())
                .bind(goods_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
                sqlx::query(
                    "UPDATE product_scale_codes SET sku_id=NULL \
                     WHERE tenant_id=$1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=$1 AND goods_id=$2)",
                )
                .bind(tenant_id.as_uuid())
                .bind(goods_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
                sqlx::query(
                    "UPDATE price_strategies SET sku_id=NULL \
                     WHERE tenant_id=$1 AND sku_id IN (SELECT id FROM skus WHERE tenant_id=$1 AND goods_id=$2)",
                )
                .bind(tenant_id.as_uuid())
                .bind(goods_id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
                sqlx::query("UPDATE product_aliases SET goods_id=NULL WHERE tenant_id=$1 AND goods_id=$2 AND COALESCE(source,'') != 'rename'")
                    .bind(tenant_id.as_uuid())
                    .bind(goods_id.as_uuid())
                    .execute(&mut *tx).await.map_err(map_sqlx_error)?;
                sqlx::query("UPDATE product_partner_links SET goods_id=NULL WHERE tenant_id=$1 AND goods_id=$2")
                    .bind(tenant_id.as_uuid())
                    .bind(goods_id.as_uuid())
                    .execute(&mut *tx).await.map_err(map_sqlx_error)?;
            }
        }

        // 幂等 + 审计（同 SQLite 逻辑）
        sqlx::query(
            "INSERT INTO idempotency_records \
             (id,tenant_id,idempotency_key,operation,reference_type,reference_id,created_at,response_json) \
             VALUES ($1,$2,$3,'goods.delete','goods',$4,CURRENT_TIMESTAMP,$5)",
        )
        .bind(Uuid::now_v7())
        .bind(tenant_id.as_uuid())
        .bind(idempotency_key)
        .bind(goods_id.as_uuid())
        .bind(Some("{}"))
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;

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
        sqlx::query(
            "INSERT INTO audit_logs \
               (id,tenant_id,user_id,action,object_type,object_id,detail,created_at) \
             VALUES ($1,$2,$3,$4,'goods',$5,$6::jsonb,$7)",
        )
        .bind(Uuid::now_v7())
        .bind(tenant_id.as_uuid())
        .bind(actor.as_uuid())
        .bind(op)
        .bind(goods_id.as_uuid())
        .bind(detail_str.clone())
        .bind(chrono::Utc::now())
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;

        if mode == GoodsDeleteMode::Business {
            for sku_row in &sku_rows {
                let sku_uuid = sku_row
                    .try_get::<uuid::Uuid, _>("id")
                    .map_err(map_sqlx_error)?;
                sqlx::query(
                    "INSERT INTO audit_logs (id,tenant_id,user_id,action,object_type,object_id,detail,created_at) \
                     VALUES ($1,$2,$3,'sku.deactivated','sku',$4,$5::jsonb,$6)",
                )
                .bind(Uuid::now_v7())
                .bind(tenant_id.as_uuid())
                .bind(actor.as_uuid())
                .bind(sku_uuid)
                .bind(r#"{"mode":"business-delete"}"#)
                .bind(chrono::Utc::now())
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
            }
        }

        let delete_value = (
            goods_snapshot.clone(),
            sku_rows
                .iter()
                .map(map_sku)
                .collect::<Result<Vec<_>, _>>()?,
        );
        let delete_response = serde_json::to_string(&delete_value)
            .map_err(|error| DomainError::infrastructure(error.to_string()))?;
        save_idempotency_response_pg(&mut tx, tenant_id, idempotency_key, &delete_response).await?;

        tx.commit().await.map_err(map_sqlx_error)?;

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

async fn insert_goods_pg(tx: &mut sqlx::PgConnection, goods: &Goods) -> Result<(), DomainError> {
    sqlx::query(
        r#"INSERT INTO goods (
            id, tenant_id, category_id, goods_code, name, spec_base, image_url,
            base_unit_id, track_batch, track_expiry, track_serial, is_service,
            is_bom_root, purchase_allowed, sales_allowed, production_consumable,
            manufactured, track_inventory, allow_negative_stock,
            reference_purchase_price, reference_sale_price, minimum_stock,
            maximum_stock, tax_rate, note, active, merged_to_goods_id,
            created_at, updated_at
        ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,
                  $20,$21,$22,$23,$24,$25,$26,$27,$28,$29)"#,
    )
    .bind(goods.id.as_uuid())
    .bind(goods.tenant_id.as_uuid())
    .bind(goods.category_id.map(|id| id.as_uuid()))
    .bind(&goods.goods_code)
    .bind(&goods.name)
    .bind(&goods.spec_base)
    .bind(&goods.image_url)
    .bind(goods.base_unit_id.map(|id| id.as_uuid()))
    .bind(goods.flags.has_batch)
    .bind(goods.flags.has_expire)
    .bind(goods.flags.has_serial_number)
    .bind(goods.flags.is_service)
    .bind(goods.flags.is_bom_root)
    .bind(goods.flags.purchase_allowed)
    .bind(goods.flags.sales_allowed)
    .bind(goods.flags.production_consumable)
    .bind(goods.flags.manufactured)
    .bind(goods.flags.track_inventory)
    .bind(goods.flags.allow_negative_stock)
    .bind(goods.reference_purchase_price.map(Price6::to_decimal))
    .bind(goods.reference_sale_price.map(Price6::to_decimal))
    .bind(goods.minimum_stock.map(Qty4::to_decimal))
    .bind(goods.maximum_stock.map(Qty4::to_decimal))
    .bind(goods.tax_rate.to_decimal())
    .bind(&goods.note)
    .bind(goods.active)
    .bind(goods.merged_to_goods_id.map(|id| id.as_uuid()))
    .bind(goods.created_at)
    .bind(goods.updated_at)
    .execute(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    Ok(())
}

async fn insert_sku_pg(tx: &mut sqlx::PgConnection, sku: &Sku) -> Result<(), DomainError> {
    sqlx::query(
        r#"INSERT INTO skus (
            id, tenant_id, goods_id, sku_code, package_spec, unit_id,
            conversion_rate, barcode, is_enabled, created_at, updated_at
        ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)"#,
    )
    .bind(sku.id.as_uuid())
    .bind(sku.tenant_id.as_uuid())
    .bind(sku.goods_id.as_uuid())
    .bind(&sku.sku_code)
    .bind(&sku.package_spec)
    .bind(sku.unit_id.map(|id| id.as_uuid()))
    .bind(sku.conversion_rate.to_decimal())
    .bind(&sku.barcode)
    .bind(sku.active)
    .bind(sku.created_at)
    .bind(sku.updated_at)
    .execute(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    Ok(())
}

pub(crate) async fn sync_goods_from_product_update_tx(
    tx: &mut sqlx::PgConnection,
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
    let sku = find_sku_by_id_tx(tx, product.tenant_id, binding.sku_id)
        .await?
        .ok_or_else(|| DomainError::not_found("绑定 SKU 不存在"))?;
    sqlx::query("SELECT id FROM goods WHERE tenant_id=$1 AND id=$2 FOR UPDATE")
        .bind(product.tenant_id.as_uuid())
        .bind(sku.goods_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx_error)?
        .ok_or_else(|| DomainError::not_found("绑定物料不存在"))?;
    // 等待物料锁期间可能恰好完成合并；必须以锁后的当前归属为准。
    let current_goods_id =
        sqlx::query_scalar::<_, Uuid>("SELECT goods_id FROM skus WHERE tenant_id=$1 AND id=$2")
            .bind(product.tenant_id.as_uuid())
            .bind(sku.id.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx_error)?
            .ok_or_else(|| DomainError::not_found("绑定 SKU 不存在"))?;
    if current_goods_id != sku.goods_id.as_uuid() {
        return Err(DomainError::conflict("绑定 SKU 的物料归属已变化，请刷新后重试").into());
    }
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
        Some(resolve_product_sync_unit_pg(tx, product.tenant_id, requested_unit_name).await?)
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
    update_goods_pg(tx, &next).await?;
    if unit_changed {
        let unit = next_unit.expect("unit_changed implies a resolved unit");
        sync_base_unit_skus_pg(tx, &previous_goods, &unit, product.updated_at, actor, key).await?;
    }
    append_goods_audit(tx, &previous_goods, &next, actor, key, next.updated_at).await?;
    Ok(())
}

async fn resolve_product_sync_unit_pg(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    requested_name: &str,
) -> Result<Unit, DomainError> {
    let existing = sqlx::query(
        "SELECT id,name FROM units WHERE tenant_id=$1 AND name=$2 \
         ORDER BY CASE WHEN code IS NULL THEN 1 ELSE 0 END,id LIMIT 1",
    )
    .bind(tenant_id.as_uuid())
    .bind(requested_name)
    .fetch_optional(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    if let Some(row) = existing {
        return Ok(Unit {
            id: read_uuid(&row, "id")?.into(),
            tenant_id,
            code: None,
            name: read_string(&row, "name")?,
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
    sqlx::query("INSERT INTO units (id,tenant_id,code,name,active) VALUES ($1,$2,NULL,$3,TRUE)")
        .bind(unit.id.as_uuid())
        .bind(tenant_id.as_uuid())
        .bind(&unit.name)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
    Ok(unit)
}

async fn sync_base_unit_skus_pg(
    tx: &mut sqlx::PgConnection,
    previous_goods: &Goods,
    new_unit: &Unit,
    updated_at: DateTime<Utc>,
    actor: UserId,
    key: &str,
) -> Result<(), DomainError> {
    // 仅迁移沿用旧基准单位且换算率为 1 的 SKU；独立包装单位及非 1 换算率不变。
    let rows = sqlx::query(
        "SELECT s.*,u.name AS unit_name FROM skus s \
         LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
         WHERE s.tenant_id=$1 AND s.goods_id=$2 AND s.conversion_rate=1 \
           AND (($3::uuid IS NOT NULL AND s.unit_id=$3) OR ($3::uuid IS NULL AND s.unit_id IS NULL)) \
         FOR UPDATE OF s",
    )
    .bind(previous_goods.tenant_id.as_uuid())
    .bind(previous_goods.id.as_uuid())
    .bind(previous_goods.base_unit_id.map(|id| id.as_uuid()))
    .fetch_all(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    let skus = rows.iter().map(map_sku).collect::<Result<Vec<_>, _>>()?;
    for previous in skus {
        let mut next = previous.clone();
        next.unit_id = Some(new_unit.id);
        next.unit_name = new_unit.name.clone();
        next.updated_at = updated_at;
        update_sku_pg(tx, &next).await?;
        sqlx::query(
            "UPDATE sku_units SET name=$3,updated_at=$4 \
             WHERE tenant_id=$1 AND sku_id=$2 AND is_base=TRUE",
        )
        .bind(previous.tenant_id.as_uuid())
        .bind(previous.id.as_uuid())
        .bind(&new_unit.name)
        .bind(updated_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
        append_sku_audit(tx, &previous, &next, actor, key, updated_at).await?;
    }
    Ok(())
}

async fn update_goods_pg(tx: &mut sqlx::PgConnection, goods: &Goods) -> Result<(), DomainError> {
    let result = sqlx::query(
        r#"UPDATE goods SET
            category_id=$3, name=$4, spec_base=$5, image_url=$6, base_unit_id=$7,
            track_batch=$8, track_expiry=$9, track_serial=$10, is_service=$11,
            is_bom_root=$12, purchase_allowed=$13, sales_allowed=$14,
            production_consumable=$15, manufactured=$16, track_inventory=$17,
            allow_negative_stock=$18, reference_purchase_price=$19,
            reference_sale_price=$20, minimum_stock=$21, maximum_stock=$22,
            tax_rate=$23, note=$24, active=$25, merged_to_goods_id=$26, updated_at=$27
           WHERE tenant_id=$1 AND id=$2"#,
    )
    .bind(goods.tenant_id.as_uuid())
    .bind(goods.id.as_uuid())
    .bind(goods.category_id.map(|id| id.as_uuid()))
    .bind(&goods.name)
    .bind(&goods.spec_base)
    .bind(&goods.image_url)
    .bind(goods.base_unit_id.map(|id| id.as_uuid()))
    .bind(goods.flags.has_batch)
    .bind(goods.flags.has_expire)
    .bind(goods.flags.has_serial_number)
    .bind(goods.flags.is_service)
    .bind(goods.flags.is_bom_root)
    .bind(goods.flags.purchase_allowed)
    .bind(goods.flags.sales_allowed)
    .bind(goods.flags.production_consumable)
    .bind(goods.flags.manufactured)
    .bind(goods.flags.track_inventory)
    .bind(goods.flags.allow_negative_stock)
    .bind(goods.reference_purchase_price.map(Price6::to_decimal))
    .bind(goods.reference_sale_price.map(Price6::to_decimal))
    .bind(goods.minimum_stock.map(Qty4::to_decimal))
    .bind(goods.maximum_stock.map(Qty4::to_decimal))
    .bind(goods.tax_rate.to_decimal())
    .bind(&goods.note)
    .bind(goods.active)
    .bind(goods.merged_to_goods_id.map(|id| id.as_uuid()))
    .bind(goods.updated_at)
    .execute(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    if result.rows_affected() == 0 {
        return Err(DomainError::not_found("物料不存在"));
    }
    Ok(())
}

async fn update_sku_pg(tx: &mut sqlx::PgConnection, sku: &Sku) -> Result<(), DomainError> {
    let result = sqlx::query(
        r#"UPDATE skus SET package_spec=$3, unit_id=$4, conversion_rate=$5,
               barcode=$6, is_enabled=$7, updated_at=$8
           WHERE tenant_id=$1 AND id=$2"#,
    )
    .bind(sku.tenant_id.as_uuid())
    .bind(sku.id.as_uuid())
    .bind(&sku.package_spec)
    .bind(sku.unit_id.map(|id| id.as_uuid()))
    .bind(sku.conversion_rate.to_decimal())
    .bind(&sku.barcode)
    .bind(sku.active)
    .bind(sku.updated_at)
    .execute(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    if result.rows_affected() == 0 {
        return Err(DomainError::not_found("SKU 不存在"));
    }
    Ok(())
}

const PRODUCT_FOR_LEGACY_PG: &str = "SELECT id,tenant_id,sku,name,specification,image_url,unit,base_unit_id,\
 category_id,purchase_allowed,sales_allowed,production_consumable,manufactured,unit_group_id,\
 reference_purchase_price,reference_sale_price,minimum_stock,maximum_stock,track_inventory,\
 allow_negative_stock,tax_rate,note,active,created_at,updated_at \
 FROM products WHERE tenant_id=$1 AND id=$2";

async fn find_product_by_id_tx(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    product_id: ProductId,
) -> Result<Option<Product>, DomainError> {
    sqlx::query_as::<_, crate::repositories::master_data::ProductRow>(PRODUCT_FOR_LEGACY_PG)
        .bind(tenant_id.as_uuid())
        .bind(product_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map(|row| row.map(Product::from))
        .map_err(map_sqlx_error)
}

const GOODS_BY_CODE_PG: &str = "SELECT g.*, u.name AS base_unit_name FROM goods g \
     LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
     WHERE g.tenant_id=$1 AND g.goods_code=$2";
const GOODS_BY_ID_PG: &str = "SELECT g.*, u.name AS base_unit_name FROM goods g \
     LEFT JOIN units u ON u.tenant_id=g.tenant_id AND u.id=g.base_unit_id \
     WHERE g.tenant_id=$1 AND g.id=$2";
const GOODS_FOR_MERGE_LOCK_PG: &str =
    "SELECT id FROM goods WHERE tenant_id=$1 AND id=$2 FOR UPDATE";
const SKU_BY_CODE_PG: &str = "SELECT s.*, u.name AS unit_name FROM skus s \
     LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
     WHERE s.tenant_id=$1 AND s.sku_code=$2";
const SKU_BY_ID_PG: &str = "SELECT s.*, u.name AS unit_name FROM skus s \
     LEFT JOIN units u ON u.tenant_id=s.tenant_id AND u.id=s.unit_id \
     WHERE s.tenant_id=$1 AND s.id=$2";

async fn find_goods_tx(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    code: &str,
) -> Result<Option<Goods>, DomainError> {
    let row = sqlx::query(GOODS_BY_CODE_PG)
        .bind(tenant_id.as_uuid())
        .bind(code.trim().to_uppercase())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
    row.as_ref().map(map_goods).transpose()
}

async fn find_goods_by_id_tx(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    id: GoodsId,
) -> Result<Option<Goods>, DomainError> {
    let row = sqlx::query(GOODS_BY_ID_PG)
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
    row.as_ref().map(map_goods).transpose()
}

async fn find_goods_by_id_pool_pg(
    pool: &PgPool,
    tenant_id: TenantId,
    id: GoodsId,
) -> Result<Option<Goods>, DomainError> {
    let row = sqlx::query(GOODS_BY_ID_PG)
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(pool)
        .await
        .map_err(map_sqlx_error)?;
    row.as_ref().map(map_goods).transpose()
}

async fn lock_goods_for_merge_pg(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    id: GoodsId,
    not_found_message: &'static str,
) -> Result<(), DomainError> {
    let found: Option<Uuid> = sqlx::query_scalar(GOODS_FOR_MERGE_LOCK_PG)
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
    if found.is_none() {
        return Err(DomainError::not_found(not_found_message));
    }
    Ok(())
}

async fn lock_merge_references_pg(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    source: GoodsId,
) -> Result<(), DomainError> {
    // 固定锁顺序：先源 SKU，再绑定旧商品，最后单据行引用的 SKU 已在上方锁定。
    // 与 SERIALIZABLE 一起，在影响复查后若有并发单据提交，本事务提交会失败并要求重试。
    sqlx::query("SELECT id FROM skus WHERE tenant_id=$1 AND goods_id=$2 ORDER BY id FOR UPDATE")
        .bind(tenant_id.as_uuid())
        .bind(source.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
    sqlx::query(
        "SELECT b.product_id FROM product_sku_bindings b \
         JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
         WHERE b.tenant_id=$1 AND s.goods_id=$2 ORDER BY b.product_id FOR UPDATE",
    )
    .bind(tenant_id.as_uuid())
    .bind(source.as_uuid())
    .execute(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    Ok(())
}

async fn find_sku_by_code_tx(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    code: &str,
) -> Result<Option<Sku>, DomainError> {
    let row = sqlx::query(SKU_BY_CODE_PG)
        .bind(tenant_id.as_uuid())
        .bind(code.trim().to_uppercase())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
    row.as_ref().map(map_sku).transpose()
}

async fn find_sku_by_id_tx(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    id: SkuId,
) -> Result<Option<Sku>, DomainError> {
    let row = sqlx::query(SKU_BY_ID_PG)
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
    row.as_ref().map(map_sku).transpose()
}

async fn find_sku_by_id_pool_pg(
    pool: &PgPool,
    tenant_id: TenantId,
    id: SkuId,
) -> Result<Option<Sku>, DomainError> {
    let row = sqlx::query(SKU_BY_ID_PG)
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(pool)
        .await
        .map_err(map_sqlx_error)?;
    row.as_ref().map(map_sku).transpose()
}

fn domain_app_error(error: jxc_application::AppError) -> DomainError {
    match error {
        jxc_application::AppError::Domain(error) => error,
        other => DomainError::infrastructure(other.to_string()),
    }
}

async fn save_idempotency_response_pg(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    key: &str,
    response_json: &str,
) -> Result<(), DomainError> {
    sqlx::query(
        "UPDATE idempotency_records SET response_json=$3 WHERE tenant_id=$1 AND idempotency_key=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(key)
    .bind(response_json)
    .execute(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    Ok(())
}

async fn idempotency_response_pg(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    key: &str,
) -> Result<String, DomainError> {
    let response: Option<String> = sqlx::query_scalar(
        "SELECT response_json FROM idempotency_records WHERE tenant_id=$1 AND idempotency_key=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(map_sqlx_error)?
    .ok_or_else(|| DomainError::conflict("幂等记录不存在"))?;
    response
        .ok_or_else(|| DomainError::conflict("首次写入响应快照缺失，请使用新的幂等键查询当前数据"))
}

async fn reserve_goods_key(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    key: &str,
    operation: &str,
    reference_type: &str,
    reference_id: &str,
) -> Result<bool, DomainError> {
    reserve_idempotency(tx, tenant_id, key, operation, reference_type, reference_id)
        .await
        .map_err(|error| match error {
            InfraError::Domain(error) => error,
            other => DomainError::infrastructure(other.to_string()),
        })
}

async fn load_binding(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    product_id: ProductId,
) -> Result<Option<ProductSkuBinding>, DomainError> {
    let row = sqlx::query(
        "SELECT sku_id,created_at FROM product_sku_bindings WHERE tenant_id=$1 AND product_id=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(product_id.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    row.map(|row| {
        Ok(ProductSkuBinding {
            tenant_id,
            product_id,
            sku_id: read_uuid(&row, "sku_id")?.into(),
            created_at: read_datetime(&row, "created_at")?,
        })
    })
    .transpose()
}

async fn load_binding_for_sku_pg(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    sku_id: SkuId,
) -> Result<Option<ProductSkuBinding>, DomainError> {
    let row = sqlx::query(
        "SELECT product_id,created_at FROM product_sku_bindings WHERE tenant_id=$1 AND sku_id=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(sku_id.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    row.map(|row| {
        Ok(ProductSkuBinding {
            tenant_id,
            product_id: read_uuid(&row, "product_id")?.into(),
            sku_id,
            created_at: read_datetime(&row, "created_at")?,
        })
    })
    .transpose()
}

async fn backfill_product_links(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    product_id: ProductId,
    sku_id: SkuId,
) -> Result<(), DomainError> {
    sqlx::query(
        "UPDATE product_aliases SET goods_id=s.goods_id FROM skus s WHERE product_aliases.tenant_id=$1 AND product_aliases.owner_id=$2 AND product_aliases.source='manual' AND s.tenant_id=$1 AND s.id=$3",
    )
    .bind(tenant_id.as_uuid())
    .bind(product_id.as_uuid())
    .bind(sku_id.as_uuid())
    .execute(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    sqlx::query("UPDATE product_barcodes SET sku_id=$3 WHERE tenant_id=$1 AND product_id=$2")
        .bind(tenant_id.as_uuid())
        .bind(product_id.as_uuid())
        .bind(sku_id.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
    sqlx::query(
        "UPDATE product_partner_links SET goods_id=s.goods_id FROM skus s WHERE product_partner_links.tenant_id=$1 AND product_partner_links.product_id=$2 AND s.tenant_id=$1 AND s.id=$3",
    )
    .bind(tenant_id.as_uuid())
    .bind(product_id.as_uuid())
    .bind(sku_id.as_uuid())
    .execute(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    sqlx::query("UPDATE product_scale_codes SET sku_id=$3 WHERE tenant_id=$1 AND product_id=$2")
        .bind(tenant_id.as_uuid())
        .bind(product_id.as_uuid())
        .bind(sku_id.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
    sqlx::query("UPDATE price_strategies SET sku_id=$3 WHERE tenant_id=$1 AND product_id=$2")
        .bind(tenant_id.as_uuid())
        .bind(product_id.as_uuid())
        .bind(sku_id.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_error)?;
    sqlx::query(
        "UPDATE goods g SET image_url=linked.image_url FROM (SELECT p.image_url FROM product_sku_bindings b JOIN products p ON p.tenant_id=b.tenant_id AND p.id=b.product_id WHERE b.tenant_id=$1 AND b.sku_id=$3 AND p.image_url IS NOT NULL AND length(btrim(p.image_url)) BETWEEN 1 AND 4000000 ORDER BY b.created_at,b.product_id LIMIT 1) linked WHERE g.tenant_id=$1 AND g.id=(SELECT goods_id FROM skus WHERE tenant_id=$1 AND id=$3) AND (g.image_url IS NULL OR length(btrim(g.image_url))=0)",
    )
    .bind(tenant_id.as_uuid())
    .bind(product_id.as_uuid())
    .bind(sku_id.as_uuid())
    .execute(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    Ok(())
}

async fn deactivation_impact_tx(
    tx: &mut sqlx::PgConnection,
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
         WHERE b.tenant_id=$1 AND b.status IN ('draft','submitted') \
           AND (($2::uuid IS NOT NULL AND d.sku_id IN (SELECT s.id FROM skus s WHERE s.tenant_id=$1 AND s.goods_id=$2)) \
                OR ($3::uuid IS NOT NULL AND d.sku_id=$3))",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.map(|id| id.as_uuid()))
    .bind(sku_id.map(|id| id.as_uuid()))
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    let open_stock_bills = open_stock_bill_numbers_pg(tx, tenant_id, goods_id, sku_id).await?;
    let (open_legacy_order_count, open_legacy_orders) =
        legacy_deactivation_orders_pg(tx, tenant_id, goods_id, sku_id).await?;
    let product_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT DISTINCT b.product_id FROM product_sku_bindings b \
         JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
         WHERE b.tenant_id=$1 AND (($2::uuid IS NOT NULL AND s.goods_id=$2) OR ($3::uuid IS NOT NULL AND b.sku_id=$3)) \
         ORDER BY b.product_id",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.map(|id| id.as_uuid()))
    .bind(sku_id.map(|id| id.as_uuid()))
    .fetch_all(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    let bound_product_ids = product_ids.into_iter().map(ProductId::from).collect();
    Ok(DeactivationImpact {
        open_stock_bills,
        open_legacy_orders,
        bound_product_ids,
        open_stock_bill_count,
        open_legacy_order_count,
    })
}

async fn open_stock_bill_numbers_pg(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    goods_id: Option<GoodsId>,
    sku_id: Option<SkuId>,
) -> Result<Vec<String>, DomainError> {
    sqlx::query_scalar(
        "SELECT DISTINCT b.bill_no FROM stock_bills b \
         JOIN stock_bill_details d ON d.tenant_id=b.tenant_id AND d.bill_id=b.id \
         WHERE b.tenant_id=$1 AND b.status IN ('draft','submitted') \
           AND (($2::uuid IS NOT NULL AND d.sku_id IN (SELECT s.id FROM skus s WHERE s.tenant_id=$1 AND s.goods_id=$2)) \
                OR ($3::uuid IS NOT NULL AND d.sku_id=$3)) \
         ORDER BY b.bill_no LIMIT 50",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.map(|id| id.as_uuid()))
    .bind(sku_id.map(|id| id.as_uuid()))
    .fetch_all(&mut *tx)
    .await
    .map_err(map_sqlx_error)
}

async fn legacy_deactivation_orders_pg(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    goods_id: Option<GoodsId>,
    sku_id: Option<SkuId>,
) -> Result<(i64, Vec<String>), DomainError> {
    let purchase_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT o.id) FROM purchase_orders o \
         JOIN purchase_order_lines l ON l.tenant_id=o.tenant_id AND l.order_id=o.id \
         WHERE o.tenant_id=$1 AND o.status IN ('draft','submitted') \
           AND l.product_id IN (SELECT b.product_id FROM product_sku_bindings b \
                JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
                WHERE b.tenant_id=$1 AND (($2::uuid IS NOT NULL AND s.goods_id=$2) OR ($3::uuid IS NOT NULL AND b.sku_id=$3)))",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.map(|id| id.as_uuid()))
    .bind(sku_id.map(|id| id.as_uuid()))
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    let sales_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT o.id) FROM sales_orders o \
         JOIN sales_order_lines l ON l.tenant_id=o.tenant_id AND l.order_id=o.id \
         WHERE o.tenant_id=$1 AND o.status IN ('draft','submitted') \
           AND l.product_id IN (SELECT b.product_id FROM product_sku_bindings b \
                JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
                WHERE b.tenant_id=$1 AND (($2::uuid IS NOT NULL AND s.goods_id=$2) OR ($3::uuid IS NOT NULL AND b.sku_id=$3)))",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.map(|id| id.as_uuid()))
    .bind(sku_id.map(|id| id.as_uuid()))
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    let purchase_numbers: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT o.order_no FROM purchase_orders o \
         JOIN purchase_order_lines l ON l.tenant_id=o.tenant_id AND l.order_id=o.id \
         WHERE o.tenant_id=$1 AND o.status IN ('draft','submitted') \
           AND l.product_id IN (SELECT b.product_id FROM product_sku_bindings b \
                JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
                WHERE b.tenant_id=$1 AND (($2::uuid IS NOT NULL AND s.goods_id=$2) OR ($3::uuid IS NOT NULL AND b.sku_id=$3))) \
         ORDER BY o.order_no LIMIT 50",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.map(|id| id.as_uuid()))
    .bind(sku_id.map(|id| id.as_uuid()))
    .fetch_all(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    let sales_numbers: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT o.order_no FROM sales_orders o \
         JOIN sales_order_lines l ON l.tenant_id=o.tenant_id AND l.order_id=o.id \
         WHERE o.tenant_id=$1 AND o.status IN ('draft','submitted') \
           AND l.product_id IN (SELECT b.product_id FROM product_sku_bindings b \
                JOIN skus s ON s.tenant_id=b.tenant_id AND s.id=b.sku_id \
                WHERE b.tenant_id=$1 AND (($2::uuid IS NOT NULL AND s.goods_id=$2) OR ($3::uuid IS NOT NULL AND b.sku_id=$3))) \
         ORDER BY o.order_no LIMIT 50",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.map(|id| id.as_uuid()))
    .bind(sku_id.map(|id| id.as_uuid()))
    .fetch_all(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    let mut numbers = purchase_numbers;
    numbers.extend(sales_numbers);
    numbers.sort();
    numbers.dedup();
    numbers.truncate(50);
    Ok((purchase_count + sales_count, numbers))
}

async fn goods_merge_impact_tx(
    tx: &mut sqlx::PgConnection,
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
    let source_sku_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM skus WHERE tenant_id=$1 AND goods_id=$2")
            .bind(tenant_id.as_uuid())
            .bind(source.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .map_err(map_sqlx_error)?;
    let active_sku_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM skus \
         WHERE tenant_id=$1 AND goods_id=$2 AND is_enabled=TRUE",
    )
    .bind(tenant_id.as_uuid())
    .bind(source.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    let stock_row_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stocks st \
         JOIN skus s ON s.tenant_id=st.tenant_id AND s.id=st.sku_id \
         WHERE st.tenant_id=$1 AND s.goods_id=$2 \
           AND (st.qty<>0 OR st.reserved_qty<>0)",
    )
    .bind(tenant_id.as_uuid())
    .bind(source.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    let stock_warehouse_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT st.warehouse_id) FROM stocks st \
         JOIN skus s ON s.tenant_id=st.tenant_id AND s.id=st.sku_id \
         WHERE st.tenant_id=$1 AND s.goods_id=$2 \
           AND (st.qty<>0 OR st.reserved_qty<>0)",
    )
    .bind(tenant_id.as_uuid())
    .bind(source.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    let external_mapping_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM external_entity_mapping \
         WHERE tenant_id=$1 AND entity_type='goods' AND target_id=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(source.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    let external_mapping_conflict_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM external_entity_mapping src \
         WHERE src.tenant_id=$1 AND src.entity_type='goods' AND src.target_id=$2 \
           AND EXISTS (SELECT 1 FROM external_entity_mapping dst \
                       WHERE dst.tenant_id=src.tenant_id \
                         AND dst.entity_type=src.entity_type \
                         AND dst.source_system=src.source_system \
                         AND dst.source_code=src.source_code \
                         AND dst.target_id=$3)",
    )
    .bind(tenant_id.as_uuid())
    .bind(source.as_uuid())
    .bind(target.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
    let external_mapping_conflicts: Vec<String> = sqlx::query_scalar(
        "SELECT src.source_system || ':' || src.source_code \
         FROM external_entity_mapping src \
         WHERE src.tenant_id=$1 AND src.entity_type='goods' AND src.target_id=$2 \
           AND EXISTS (SELECT 1 FROM external_entity_mapping dst \
                       WHERE dst.tenant_id=src.tenant_id \
                         AND dst.entity_type=src.entity_type \
                         AND dst.source_system=src.source_system \
                         AND dst.source_code=src.source_code \
                         AND dst.target_id=$3) \
         ORDER BY src.source_system,src.source_code LIMIT 50",
    )
    .bind(tenant_id.as_uuid())
    .bind(source.as_uuid())
    .bind(target.as_uuid())
    .fetch_all(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;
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

async fn goods_delete_impact_pg_tx(
    tx: &mut sqlx::PgConnection,
    tenant_id: TenantId,
    goods_id: GoodsId,
) -> Result<GoodsDeleteImpact, DomainError> {
    let stock_qty_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stocks s \
         JOIN skus sk ON sk.tenant_id=s.tenant_id AND sk.id=s.sku_id \
         WHERE s.tenant_id=$1 AND sk.goods_id=$2 AND s.qty > 0",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;

    let active_reservation_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_reservations r \
         JOIN skus sk ON sk.tenant_id=r.tenant_id AND sk.id=r.sku_id \
         WHERE r.tenant_id=$1 AND sk.goods_id=$2 AND r.remaining_qty > 0",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;

    let stock_bill_detail_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM stock_bill_details d \
         JOIN skus sk ON sk.tenant_id=d.tenant_id AND sk.id=d.sku_id \
         WHERE d.tenant_id=$1 AND sk.goods_id=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;

    let legacy_order_line_rows: i64 = sqlx::query_scalar(
        "SELECT \
         (SELECT COUNT(*) FROM purchase_order_lines l \
          JOIN product_sku_bindings b ON b.product_id=l.product_id \
          JOIN skus sk ON sk.tenant_id=b.tenant_id AND sk.id=b.sku_id \
          WHERE l.tenant_id=$1 AND sk.goods_id=$2) + \
         (SELECT COUNT(*) FROM sales_order_lines l \
          JOIN product_sku_bindings b ON b.product_id=l.product_id \
          JOIN skus sk ON sk.tenant_id=b.tenant_id AND sk.id=b.sku_id \
          WHERE l.tenant_id=$1 AND sk.goods_id=$2)",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;

    let expiry_alert_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM expiry_alerts e \
         JOIN skus sk ON sk.tenant_id=e.tenant_id AND sk.id=e.sku_id \
         WHERE e.tenant_id=$1 AND sk.goods_id=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;

    let bound_legacy_products: Vec<ProductId> = sqlx::query_scalar(
        "SELECT DISTINCT b.product_id FROM product_sku_bindings b \
         JOIN skus sk ON sk.tenant_id=b.tenant_id AND sk.id=b.sku_id \
         WHERE b.tenant_id=$1 AND sk.goods_id=$2 \
         ORDER BY b.product_id",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.as_uuid())
    .fetch_all(&mut *tx)
    .await
    .map_err(map_sqlx_error)?
    .into_iter()
    .map(|uuid: uuid::Uuid| ProductId::from(uuid))
    .collect();

    let sku_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM skus WHERE tenant_id=$1 AND goods_id=$2")
            .bind(tenant_id.as_uuid())
            .bind(goods_id.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .map_err(map_sqlx_error)?;

    let sku_with_non_null_fk_count: i64 = if sku_count == 0 {
        0
    } else {
        sqlx::query_scalar(
            "SELECT COUNT(DISTINCT sk.id) FROM skus sk \
             WHERE sk.tenant_id=$1 AND sk.goods_id=$2 AND ( \
                 EXISTS (SELECT 1 FROM stocks s WHERE s.tenant_id=$1 AND s.sku_id=sk.id) \
                 OR EXISTS (SELECT 1 FROM stock_reservations r WHERE r.tenant_id=$1 AND r.sku_id=sk.id) \
                 OR EXISTS (SELECT 1 FROM stock_flows f WHERE f.tenant_id=$1 AND f.sku_id=sk.id) \
                 OR EXISTS (SELECT 1 FROM stock_cost_flows c WHERE c.tenant_id=$1 AND c.sku_id=sk.id) \
                 OR EXISTS (SELECT 1 FROM stock_bill_details d WHERE d.tenant_id=$1 AND d.sku_id=sk.id) \
                 OR EXISTS (SELECT 1 FROM product_sku_bindings b WHERE b.tenant_id=$1 AND b.sku_id=sk.id) \
                 OR EXISTS (SELECT 1 FROM expiry_alerts e WHERE e.tenant_id=$1 AND e.sku_id=sk.id) \
             )",
        )
        .bind(tenant_id.as_uuid())
        .bind(goods_id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(map_sqlx_error)?
    };

    let bound_legacy_product_count = bound_legacy_products.len() as i64;

    // rename 别名受不可变触发器保护，删除时无法把 goods_id 置空；必须阻断物理删除。
    let immutable_rename_alias_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM product_aliases \
         WHERE tenant_id=$1 AND goods_id=$2 AND source='rename'",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;

    // 已合并源物料通过 merged_to_goods_id 指向目标；删除目标会留下悬空合并指针。
    let merged_source_goods_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM goods WHERE tenant_id=$1 AND merged_to_goods_id=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(goods_id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(map_sqlx_error)?;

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

fn map_goods(row: &PgRow) -> Result<Goods, DomainError> {
    let reference_purchase_price = read_optional_decimal(row, "reference_purchase_price")?
        .map(Price6::from_decimal)
        .transpose()?;
    let reference_sale_price = read_optional_decimal(row, "reference_sale_price")?
        .map(Price6::from_decimal)
        .transpose()?;
    let minimum_stock = read_optional_decimal(row, "minimum_stock")?
        .map(Qty4::from_decimal)
        .transpose()?;
    let maximum_stock = read_optional_decimal(row, "maximum_stock")?
        .map(Qty4::from_decimal)
        .transpose()?;

    Ok(Goods {
        id: read_uuid(row, "id")?.into(),
        tenant_id: read_uuid(row, "tenant_id")?.into(),
        category_id: read_optional_uuid(row, "category_id")?.map(CategoryId::from),
        goods_code: read_string(row, "goods_code")?,
        name: read_string(row, "name")?,
        spec_base: read_optional_string(row, "spec_base")?,
        image_url: read_optional_string(row, "image_url")?,
        base_unit_id: read_optional_uuid(row, "base_unit_id")?.map(UnitId::from),
        base_unit_name: read_optional_string(row, "base_unit_name")?.unwrap_or_default(),
        flags: GoodsFlags {
            has_batch: read_bool(row, "track_batch")?,
            has_expire: read_bool(row, "track_expiry")?,
            has_serial_number: read_bool(row, "track_serial")?,
            is_service: read_bool(row, "is_service")?,
            is_bom_root: read_bool(row, "is_bom_root")?,
            purchase_allowed: read_bool(row, "purchase_allowed")?,
            sales_allowed: read_bool(row, "sales_allowed")?,
            production_consumable: read_bool(row, "production_consumable")?,
            manufactured: read_bool(row, "manufactured")?,
            track_inventory: read_bool(row, "track_inventory")?,
            allow_negative_stock: read_bool(row, "allow_negative_stock")?,
        },
        reference_purchase_price,
        reference_sale_price,
        minimum_stock,
        maximum_stock,
        tax_rate: Rate6::from_decimal(read_decimal(row, "tax_rate")?)?,
        note: read_optional_string(row, "note")?,
        active: read_bool(row, "active")?,
        merged_to_goods_id: read_optional_uuid(row, "merged_to_goods_id")?.map(GoodsId::from),
        created_at: read_datetime(row, "created_at")?,
        updated_at: read_datetime(row, "updated_at")?,
    })
}

fn map_sku(row: &PgRow) -> Result<Sku, DomainError> {
    Ok(Sku {
        id: read_uuid(row, "id")?.into(),
        tenant_id: read_uuid(row, "tenant_id")?.into(),
        goods_id: read_uuid(row, "goods_id")?.into(),
        sku_code: read_string(row, "sku_code")?,
        barcode: read_optional_string(row, "barcode")?,
        package_spec: read_optional_string(row, "package_spec")?,
        unit_id: read_optional_uuid(row, "unit_id")?.map(UnitId::from),
        unit_name: read_optional_string(row, "unit_name")?.unwrap_or_default(),
        conversion_rate: Rate6::from_decimal(read_decimal(row, "conversion_rate")?)?,
        active: read_bool(row, "is_enabled")?,
        created_at: read_datetime(row, "created_at")?,
        updated_at: read_datetime(row, "updated_at")?,
    })
}

pub(crate) fn read_uuid(row: &PgRow, column: &str) -> Result<Uuid, DomainError> {
    row.try_get::<Uuid, _>(column).map_err(map_sqlx_error)
}

pub(crate) fn read_optional_uuid(row: &PgRow, column: &str) -> Result<Option<Uuid>, DomainError> {
    row.try_get::<Option<Uuid>, _>(column)
        .map_err(map_sqlx_error)
}

pub(crate) fn read_string(row: &PgRow, column: &str) -> Result<String, DomainError> {
    row.try_get::<String, _>(column).map_err(map_sqlx_error)
}

pub(crate) fn read_optional_string(
    row: &PgRow,
    column: &str,
) -> Result<Option<String>, DomainError> {
    row.try_get::<Option<String>, _>(column)
        .map_err(map_sqlx_error)
}

fn read_bool(row: &PgRow, column: &str) -> Result<bool, DomainError> {
    row.try_get::<bool, _>(column).map_err(map_sqlx_error)
}

fn read_decimal(row: &PgRow, column: &str) -> Result<Decimal, DomainError> {
    row.try_get::<Decimal, _>(column).map_err(map_sqlx_error)
}

fn read_optional_decimal(row: &PgRow, column: &str) -> Result<Option<Decimal>, DomainError> {
    row.try_get::<Option<Decimal>, _>(column)
        .map_err(map_sqlx_error)
}

pub(crate) fn read_datetime(row: &PgRow, column: &str) -> Result<DateTime<Utc>, DomainError> {
    row.try_get::<DateTime<Utc>, _>(column)
        .map_err(map_sqlx_error)
}

fn map_sqlx_error(error: sqlx::Error) -> DomainError {
    if let Some(database_error) = error.as_database_error() {
        if database_error.code().as_deref() == Some("40001") {
            return DomainError::conflict("并发单据或主数据操作导致合并条件变化，请重新预览后重试");
        }
        if database_error.is_unique_violation() {
            return DomainError::conflict("编码或唯一约束冲突");
        }
        if database_error.is_foreign_key_violation() {
            return DomainError::not_found("关联的租户、分类、单位、物料或 SKU 不存在");
        }
        if database_error.is_check_violation() {
            return DomainError::validation(database_error.message());
        }
    }
    DomainError::infrastructure(error.to_string())
}
