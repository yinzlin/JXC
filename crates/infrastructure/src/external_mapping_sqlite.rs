#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use sqlx::{SqliteConnection, SqlitePool};
use uuid::Uuid;

use jxc_domain::*;

use crate::{
    error::InfraError,
    sqlite::{
        support,
        write::{begin_immediate, reserve_idempotency},
    },
};

pub struct SqliteExternalMappingRepository {
    pool: SqlitePool,
}

impl SqliteExternalMappingRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ExternalMappingRepository for SqliteExternalMappingRepository {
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
             WHERE tenant_id=?1 AND entity_type=?2 AND source_system=?3 AND source_code=?4",
        )
        .bind(tenant_id.to_string())
        .bind(entity_type.as_str())
        .bind(source_system)
        .bind(source_code)
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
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
             FROM external_entity_mapping WHERE tenant_id=?1 AND id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        row.as_ref().map(map_row).transpose()
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        filter: ExternalMappingFilter,
    ) -> Result<Page<ExternalMapping>, DomainError> {
        let entity_type = filter.entity_type.map(ExternalEntityType::as_str);
        let target_id = filter.target_id.map(|id| id.to_string());
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM external_entity_mapping \
             WHERE tenant_id=?1 \
               AND (?2 IS NULL OR entity_type=?2) \
               AND (?3 IS NULL OR source_system=?3) \
               AND (?4 IS NULL OR target_id=?4)",
        )
        .bind(tenant_id.to_string())
        .bind(entity_type)
        .bind(&filter.source_system)
        .bind(&target_id)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;

        let rows = sqlx::query(
            "SELECT id,tenant_id,entity_type,source_system,source_code,target_id,\
                    match_type,confidence AS confidence_raw,batch_id,created_at \
             FROM external_entity_mapping \
             WHERE tenant_id=?1 \
               AND (?2 IS NULL OR entity_type=?2) \
               AND (?3 IS NULL OR source_system=?3) \
               AND (?4 IS NULL OR target_id=?4) \
             ORDER BY entity_type,source_system,source_code,id \
             LIMIT ?5 OFFSET ?6",
        )
        .bind(tenant_id.to_string())
        .bind(entity_type)
        .bind(&filter.source_system)
        .bind(target_id)
        .bind(filter.limit.clamp(1, 200))
        .bind(filter.offset.max(0))
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let items = rows.iter().map(map_row).collect::<Result<Vec<_>, _>>()?;
        Ok(Page { items, total })
    }

    async fn bind(
        &self,
        mapping: &ExternalMapping,
        idempotency_key: &str,
    ) -> Result<ExternalMapping, DomainError> {
        let mut tx = begin_immediate(&self.pool)
            .await
            .map_err(|error| DomainError::infrastructure(error.to_string()))?;
        let inserted = reserve_idempotency(
            &mut tx,
            mapping.tenant_id,
            idempotency_key,
            "external_mapping.bind",
            "external_source",
            &mapping.source_reference(),
        )
        .await
        .map_err(|error| match error {
            jxc_application::AppError::Domain(error) => error,
            other => DomainError::infrastructure(other.to_string()),
        })?;

        let existing = find_by_source_tx(
            &mut tx,
            mapping.tenant_id,
            mapping.entity_type,
            &mapping.source_system,
            &mapping.source_code,
        )
        .await?;
        if let Some(existing) = existing {
            if existing.target_id != mapping.target_id {
                return Err(DomainError::conflict(
                    "来源编码已绑定到其他目标，请先解绑再重新绑定",
                ));
            }
            tx.commit()
                .await
                .map_err(|error| DomainError::infrastructure(error.to_string()))?;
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
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        )
        .bind(mapping.id.to_string())
        .bind(mapping.tenant_id.to_string())
        .bind(mapping.entity_type.as_str())
        .bind(&mapping.source_system)
        .bind(&mapping.source_code)
        .bind(mapping.target_id.to_string())
        .bind(mapping.match_type.as_str())
        .bind(mapping.confidence_raw)
        .bind(mapping.batch_id.map(|id| id.to_string()))
        .bind(support::timestamp(mapping.created_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        tx.commit()
            .await
            .map_err(|error| DomainError::infrastructure(error.to_string()))?;
        Ok(mapping.clone())
    }

    async fn unbind(
        &self,
        tenant_id: TenantId,
        id: ExternalMappingId,
        idempotency_key: &str,
    ) -> Result<(), DomainError> {
        let mut tx = begin_immediate(&self.pool)
            .await
            .map_err(|error| DomainError::infrastructure(error.to_string()))?;
        let inserted = reserve_idempotency(
            &mut tx,
            tenant_id,
            idempotency_key,
            "external_mapping.unbind",
            "external_mapping",
            &id.to_string(),
        )
        .await
        .map_err(|error| match error {
            jxc_application::AppError::Domain(error) => error,
            other => DomainError::infrastructure(other.to_string()),
        })?;
        if !inserted {
            tx.commit()
                .await
                .map_err(|error| DomainError::infrastructure(error.to_string()))?;
            return Ok(());
        }
        let result =
            sqlx::query("DELETE FROM external_entity_mapping WHERE tenant_id=?1 AND id=?2")
                .bind(tenant_id.to_string())
                .bind(id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(InfraError::from)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("外部编码映射不存在"));
        }
        tx.commit()
            .await
            .map_err(|error| DomainError::infrastructure(error.to_string()))?;
        Ok(())
    }
}

async fn find_by_source_tx(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    entity_type: ExternalEntityType,
    source_system: &str,
    source_code: &str,
) -> Result<Option<ExternalMapping>, DomainError> {
    let row = sqlx::query(
        "SELECT id,tenant_id,entity_type,source_system,source_code,target_id,\
                match_type,confidence AS confidence_raw,batch_id,created_at \
         FROM external_entity_mapping \
         WHERE tenant_id=?1 AND entity_type=?2 AND source_system=?3 AND source_code=?4",
    )
    .bind(tenant_id.to_string())
    .bind(entity_type.as_str())
    .bind(source_system)
    .bind(source_code)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    row.as_ref().map(map_row).transpose()
}

async fn validate_target(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    entity_type: ExternalEntityType,
    target_id: Uuid,
) -> Result<(), DomainError> {
    let (sql, label) = match entity_type {
        ExternalEntityType::Goods => (
            "SELECT EXISTS(SELECT 1 FROM goods WHERE tenant_id=?1 AND id=?2)",
            "物料",
        ),
        ExternalEntityType::Sku => (
            "SELECT EXISTS(SELECT 1 FROM skus WHERE tenant_id=?1 AND id=?2)",
            "SKU",
        ),
        ExternalEntityType::Partner => (
            "SELECT EXISTS(SELECT 1 FROM partners WHERE tenant_id=?1 AND id=?2)",
            "往来单位",
        ),
        ExternalEntityType::Warehouse => (
            "SELECT EXISTS(SELECT 1 FROM warehouses WHERE tenant_id=?1 AND id=?2)",
            "仓库",
        ),
    };
    let exists: i64 = sqlx::query_scalar(sql)
        .bind(tenant_id.to_string())
        .bind(target_id.to_string())
        .fetch_one(&mut *tx)
        .await
        .map_err(InfraError::from)?;
    if exists == 0 {
        return Err(DomainError::not_found(format!(
            "{label}目标不存在或不属于当前租户"
        )));
    }
    Ok(())
}

fn map_row(row: &sqlx::sqlite::SqliteRow) -> Result<ExternalMapping, DomainError> {
    let entity_type = ExternalEntityType::parse(&support::text(row, "entity_type")?)?;
    let match_type = MappingMatchType::parse(&support::text(row, "match_type")?)?;
    let id = parse_uuid(&support::text(row, "id")?)?;
    let tenant_id = parse_uuid(&support::text(row, "tenant_id")?)?;
    let target_id = parse_uuid(&support::text(row, "target_id")?)?;
    let batch_id = support::optional_text(row, "batch_id")?
        .map(|value| parse_uuid(&value))
        .transpose()?;
    Ok(ExternalMapping {
        id: ExternalMappingId::from(id),
        tenant_id: TenantId::from(tenant_id),
        entity_type,
        source_system: support::text(row, "source_system")?,
        source_code: support::text(row, "source_code")?,
        target_id,
        match_type,
        confidence_raw: support::integer(row, "confidence_raw")? as i32,
        batch_id,
        created_at: support::datetime(row, "created_at")?,
    })
}

fn parse_uuid(value: &str) -> Result<Uuid, DomainError> {
    value
        .parse()
        .map_err(|error| DomainError::infrastructure(format!("无效 UUID `{value}`: {error}")))
}
