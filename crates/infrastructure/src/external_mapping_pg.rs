#![cfg(feature = "postgres")]

use async_trait::async_trait;
use rust_decimal::{Decimal, prelude::ToPrimitive};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction, postgres::PgRow};
use uuid::Uuid;

use jxc_domain::*;

use crate::{error::database_to_domain, write::reserve_idempotency};

pub struct PgExternalMappingRepository {
    pool: PgPool,
}

impl PgExternalMappingRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ExternalMappingRepository for PgExternalMappingRepository {
    async fn find_by_source(
        &self,
        tenant_id: TenantId,
        entity_type: ExternalEntityType,
        source_system: &str,
        source_code: &str,
    ) -> Result<Option<ExternalMapping>, DomainError> {
        let row = sqlx::query(
            "SELECT id,tenant_id,entity_type,source_system,source_code,target_id,\
                    match_type,confidence AS confidence_raw,batch_id,created_at \
             FROM external_entity_mapping \
             WHERE tenant_id=$1 AND entity_type=$2 AND source_system=$3 AND source_code=$4",
        )
        .bind(tenant_id.as_uuid())
        .bind(entity_type.as_str())
        .bind(source_system)
        .bind(source_code)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.as_ref().map(map_row).transpose()
    }

    async fn get(
        &self,
        tenant_id: TenantId,
        id: ExternalMappingId,
    ) -> Result<Option<ExternalMapping>, DomainError> {
        let row = sqlx::query(
            "SELECT id,tenant_id,entity_type,source_system,source_code,target_id,\
                    match_type,confidence AS confidence_raw,batch_id,created_at \
             FROM external_entity_mapping WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.as_ref().map(map_row).transpose()
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        filter: ExternalMappingFilter,
    ) -> Result<Page<ExternalMapping>, DomainError> {
        let entity_type = filter.entity_type.map(ExternalEntityType::as_str);
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM external_entity_mapping \
             WHERE tenant_id=$1 \
               AND ($2::text IS NULL OR entity_type=$2) \
               AND ($3::text IS NULL OR source_system=$3) \
               AND ($4::uuid IS NULL OR target_id=$4)",
        )
        .bind(tenant_id.as_uuid())
        .bind(entity_type)
        .bind(&filter.source_system)
        .bind(filter.target_id)
        .fetch_one(&self.pool)
        .await
        .map_err(database_to_domain)?;
        let rows = sqlx::query(
            "SELECT id,tenant_id,entity_type,source_system,source_code,target_id,\
                    match_type,confidence AS confidence_raw,batch_id,created_at \
             FROM external_entity_mapping \
             WHERE tenant_id=$1 \
               AND ($2::text IS NULL OR entity_type=$2) \
               AND ($3::text IS NULL OR source_system=$3) \
               AND ($4::uuid IS NULL OR target_id=$4) \
             ORDER BY entity_type,source_system,source_code,id \
             LIMIT $5 OFFSET $6",
        )
        .bind(tenant_id.as_uuid())
        .bind(entity_type)
        .bind(&filter.source_system)
        .bind(filter.target_id)
        .bind(filter.limit.clamp(1, 200))
        .bind(filter.offset.max(0))
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;
        let items = rows.iter().map(map_row).collect::<Result<Vec<_>, _>>()?;
        Ok(Page { items, total })
    }

    async fn bind(
        &self,
        mapping: &ExternalMapping,
        idempotency_key: &str,
    ) -> Result<ExternalMapping, DomainError> {
        let mut tx = self.pool.begin().await.map_err(database_to_domain)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!(
                "jxc-external-mapping:{}:{}",
                mapping.tenant_id,
                mapping.source_reference()
            ))
            .execute(&mut *tx)
            .await
            .map_err(database_to_domain)?;
        let inserted = reserve_idempotency(
            &mut tx,
            mapping.tenant_id,
            idempotency_key,
            "external_mapping.bind",
            "external_source",
            &mapping.source_reference(),
        )
        .await
        .map_err(DomainError::from)?;

        if let Some(existing) = find_by_source_tx(
            &mut tx,
            mapping.tenant_id,
            mapping.entity_type,
            &mapping.source_system,
            &mapping.source_code,
        )
        .await?
        {
            if existing.target_id != mapping.target_id {
                return Err(DomainError::conflict(
                    "来源编码已绑定到其他目标，请先解绑再重新绑定",
                ));
            }
            tx.commit().await.map_err(database_to_domain)?;
            return Ok(existing);
        }
        if !inserted {
            return Err(DomainError::conflict(
                "幂等键对应的首次绑定记录已不存在，请使用新的幂等键查询后重试",
            ));
        }
        validate_target(
            &mut tx,
            mapping.tenant_id,
            mapping.entity_type,
            mapping.target_id,
        )
        .await?;
        sqlx::query(
            "INSERT INTO external_entity_mapping \
             (id,tenant_id,entity_type,source_system,source_code,target_id,match_type,\
              confidence,batch_id,created_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
        )
        .bind(mapping.id.as_uuid())
        .bind(mapping.tenant_id.as_uuid())
        .bind(mapping.entity_type.as_str())
        .bind(&mapping.source_system)
        .bind(&mapping.source_code)
        .bind(mapping.target_id)
        .bind(mapping.match_type.as_str())
        .bind(Decimal::new(i64::from(mapping.confidence_raw), 4))
        .bind(mapping.batch_id)
        .bind(mapping.created_at)
        .execute(&mut *tx)
        .await
        .map_err(database_to_domain)?;
        tx.commit().await.map_err(database_to_domain)?;
        Ok(mapping.clone())
    }

    async fn unbind(
        &self,
        tenant_id: TenantId,
        id: ExternalMappingId,
        idempotency_key: &str,
    ) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(database_to_domain)?;
        let inserted = reserve_idempotency(
            &mut tx,
            tenant_id,
            idempotency_key,
            "external_mapping.unbind",
            "external_mapping",
            &id.to_string(),
        )
        .await
        .map_err(DomainError::from)?;
        if !inserted {
            tx.commit().await.map_err(database_to_domain)?;
            return Ok(());
        }
        let result =
            sqlx::query("DELETE FROM external_entity_mapping WHERE tenant_id=$1 AND id=$2")
                .bind(tenant_id.as_uuid())
                .bind(id.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(database_to_domain)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("外部编码映射不存在"));
        }
        tx.commit().await.map_err(database_to_domain)?;
        Ok(())
    }
}

async fn find_by_source_tx(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    entity_type: ExternalEntityType,
    source_system: &str,
    source_code: &str,
) -> Result<Option<ExternalMapping>, DomainError> {
    let row = sqlx::query(
        "SELECT id,tenant_id,entity_type,source_system,source_code,target_id,\
                match_type,confidence AS confidence_raw,batch_id,created_at \
         FROM external_entity_mapping \
         WHERE tenant_id=$1 AND entity_type=$2 AND source_system=$3 AND source_code=$4",
    )
    .bind(tenant_id.as_uuid())
    .bind(entity_type.as_str())
    .bind(source_system)
    .bind(source_code)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_to_domain)?;
    row.as_ref().map(map_row).transpose()
}

async fn validate_target(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: TenantId,
    entity_type: ExternalEntityType,
    target_id: Uuid,
) -> Result<(), DomainError> {
    let (sql, label) = match entity_type {
        ExternalEntityType::Goods => (
            "SELECT EXISTS(SELECT 1 FROM goods WHERE tenant_id=$1 AND id=$2)",
            "物料",
        ),
        ExternalEntityType::Sku => (
            "SELECT EXISTS(SELECT 1 FROM skus WHERE tenant_id=$1 AND id=$2)",
            "SKU",
        ),
        ExternalEntityType::Partner => (
            "SELECT EXISTS(SELECT 1 FROM partners WHERE tenant_id=$1 AND id=$2)",
            "往来单位",
        ),
        ExternalEntityType::Warehouse => (
            "SELECT EXISTS(SELECT 1 FROM warehouses WHERE tenant_id=$1 AND id=$2)",
            "仓库",
        ),
    };
    let exists: bool = sqlx::query_scalar(sql)
        .bind(tenant_id.as_uuid())
        .bind(target_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(database_to_domain)?;
    if !exists {
        return Err(DomainError::not_found(format!(
            "{label}目标不存在或不属于当前租户"
        )));
    }
    Ok(())
}

fn map_row(row: &PgRow) -> Result<ExternalMapping, DomainError> {
    let confidence: Decimal = row.try_get("confidence_raw").map_err(database_to_domain)?;
    let scaled = confidence * Decimal::from(10_000);
    if scaled.fract() != Decimal::ZERO {
        return Err(DomainError::infrastructure(
            "数据库映射置信度不是四位定点整数",
        ));
    }
    let confidence_raw = scaled
        .to_i32()
        .filter(|raw| (0..=10_000).contains(raw))
        .ok_or_else(|| DomainError::infrastructure("数据库映射置信度超出范围"))?;
    Ok(ExternalMapping {
        id: ExternalMappingId::from(row.try_get::<Uuid, _>("id").map_err(database_to_domain)?),
        tenant_id: TenantId::from(
            row.try_get::<Uuid, _>("tenant_id")
                .map_err(database_to_domain)?,
        ),
        entity_type: ExternalEntityType::parse(
            &row.try_get::<String, _>("entity_type")
                .map_err(database_to_domain)?,
        )?,
        source_system: row
            .try_get::<String, _>("source_system")
            .map_err(database_to_domain)?,
        source_code: row
            .try_get::<String, _>("source_code")
            .map_err(database_to_domain)?,
        target_id: row
            .try_get::<Uuid, _>("target_id")
            .map_err(database_to_domain)?,
        match_type: MappingMatchType::parse(
            &row.try_get::<String, _>("match_type")
                .map_err(database_to_domain)?,
        )?,
        confidence_raw,
        batch_id: row
            .try_get::<Option<Uuid>, _>("batch_id")
            .map_err(database_to_domain)?,
        created_at: row.try_get("created_at").map_err(database_to_domain)?,
    })
}
