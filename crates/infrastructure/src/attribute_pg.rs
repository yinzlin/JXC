#![cfg(feature = "postgres")]

use async_trait::async_trait;
use chrono::Utc;
use serde_json::Value;
use sqlx::{AssertSqlSafe, PgPool, Row};

use jxc_domain::*;

use crate::error::InfraError;

pub struct PgAttributeRepository {
    pool: PgPool,
}

impl PgAttributeRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn map_definition(row: &sqlx::postgres::PgRow) -> Result<AttributeDefinition, InfraError> {
    let value_type = row.try_get::<String, _>("value_type")?;
    let value_type = AttributeValueType::parse(&value_type)
        .ok_or_else(|| InfraError::message("无效属性类型"))?;
    let status = row.try_get::<String, _>("status")?;
    let status = AttributeDefinitionStatus::parse(&status)
        .ok_or_else(|| InfraError::message("无效属性定义状态"))?;
    let options: Value = row.try_get("options_json")?;
    let options = serde_json::from_value(options)
        .map_err(|error| InfraError::message(format!("无效属性可选项: {error}")))?;
    Ok(AttributeDefinition {
        id: row.try_get::<uuid::Uuid, _>("id")?.into(),
        tenant_id: row.try_get::<uuid::Uuid, _>("tenant_id")?.into(),
        code: row.try_get("code")?,
        name: row.try_get("name")?,
        value_type,
        version: row.try_get("version")?,
        status,
        effective_from: row.try_get("effective_from")?,
        effective_to: row.try_get("effective_to")?,
        max_length: row.try_get::<Option<i32>, _>("max_length")?,
        options,
        industry_code: row.try_get("industry_code")?,
        remark: row.try_get("remark")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_value(row: &sqlx::postgres::PgRow) -> Result<GoodsAttributeValue, InfraError> {
    Ok(GoodsAttributeValue {
        id: row.try_get::<uuid::Uuid, _>("id")?.into(),
        tenant_id: row.try_get::<uuid::Uuid, _>("tenant_id")?.into(),
        goods_id: row.try_get::<uuid::Uuid, _>("goods_id")?.into(),
        definition_id: row.try_get::<uuid::Uuid, _>("definition_id")?.into(),
        value: row.try_get("value")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

const DEFINITION_COLUMNS: &str = "id,tenant_id,code,name,value_type,version,status, \
     effective_from,effective_to,max_length,options_json,industry_code,remark,created_at,updated_at";

#[async_trait]
impl AttributeRepository for PgAttributeRepository {
    async fn create_definition(&self, definition: &AttributeDefinition) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO attribute_definition \
             (id,tenant_id,code,name,value_type,version,status,effective_from,effective_to, \
              max_length,options_json,industry_code,remark,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)",
        )
        .bind(definition.id.as_uuid())
        .bind(definition.tenant_id.as_uuid())
        .bind(&definition.code)
        .bind(&definition.name)
        .bind(definition.value_type.as_str())
        .bind(&definition.version)
        .bind(definition.status.as_str())
        .bind(definition.effective_from)
        .bind(definition.effective_to)
        .bind(definition.max_length)
        .bind(
            serde_json::to_value(&definition.options)
                .map_err(|error| InfraError::message(format!("属性可选项序列化失败: {error}")))?,
        )
        .bind(&definition.industry_code)
        .bind(&definition.remark)
        .bind(definition.created_at)
        .bind(definition.updated_at)
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn update_definition(&self, definition: &AttributeDefinition) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE attribute_definition SET name=$3,version=$4,status=$5,effective_from=$6, \
             effective_to=$7,max_length=$8,options_json=$9,industry_code=$10,remark=$11, \
             updated_at=$12 WHERE tenant_id=$1 AND id=$2",
        )
        .bind(definition.tenant_id.as_uuid())
        .bind(definition.id.as_uuid())
        .bind(&definition.name)
        .bind(&definition.version)
        .bind(definition.status.as_str())
        .bind(definition.effective_from)
        .bind(definition.effective_to)
        .bind(definition.max_length)
        .bind(
            serde_json::to_value(&definition.options)
                .map_err(|error| InfraError::message(format!("属性可选项序列化失败: {error}")))?,
        )
        .bind(&definition.industry_code)
        .bind(&definition.remark)
        .bind(definition.updated_at)
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn find_definition(
        &self,
        tenant_id: TenantId,
        id: AttributeDefinitionId,
    ) -> Result<Option<AttributeDefinition>, DomainError> {
        let sql = format!(
            "SELECT {DEFINITION_COLUMNS} FROM attribute_definition WHERE tenant_id=$1 AND id=$2"
        );
        let row = sqlx::query(AssertSqlSafe(sql.as_str()))
            .bind(tenant_id.as_uuid())
            .bind(id.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(InfraError::from)?;
        row.map(|row| map_definition(&row))
            .transpose()
            .map_err(Into::into)
    }

    async fn find_definition_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
        version: &str,
    ) -> Result<Option<AttributeDefinition>, DomainError> {
        let sql = format!(
            "SELECT {DEFINITION_COLUMNS} FROM attribute_definition \
             WHERE tenant_id=$1 AND code=$2 AND version=$3"
        );
        let row = sqlx::query(AssertSqlSafe(sql.as_str()))
            .bind(tenant_id.as_uuid())
            .bind(code)
            .bind(version)
            .fetch_optional(&self.pool)
            .await
            .map_err(InfraError::from)?;
        row.map(|row| map_definition(&row))
            .transpose()
            .map_err(Into::into)
    }

    async fn list_definitions(
        &self,
        tenant_id: TenantId,
        status: Option<AttributeDefinitionStatus>,
        industry_code: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<AttributeDefinition>, DomainError> {
        let status = status.map(|value| value.as_str().to_string());
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM attribute_definition WHERE tenant_id=$1 \
             AND ($2::text IS NULL OR status=$2) \
             AND ($3::text IS NULL OR industry_code=$3)",
        )
        .bind(tenant_id.as_uuid())
        .bind(&status)
        .bind(industry_code)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let sql = format!(
            "SELECT {DEFINITION_COLUMNS} FROM attribute_definition \
             WHERE tenant_id=$1 AND ($2::text IS NULL OR status=$2) \
             AND ($3::text IS NULL OR industry_code=$3) \
             ORDER BY code,version DESC LIMIT $4 OFFSET $5"
        );
        let rows = sqlx::query(AssertSqlSafe(sql.as_str()))
            .bind(tenant_id.as_uuid())
            .bind(&status)
            .bind(industry_code)
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        Ok(Page {
            items: rows.iter().map(map_definition).collect::<Result<_, _>>()?,
            total,
        })
    }

    async fn deactivate_other_versions(
        &self,
        tenant_id: TenantId,
        code: &str,
        except_id: AttributeDefinitionId,
    ) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE attribute_definition SET status='disabled', updated_at=$4 \
             WHERE tenant_id=$1 AND code=$2 AND status='active' AND id<>$3",
        )
        .bind(tenant_id.as_uuid())
        .bind(code)
        .bind(except_id.as_uuid())
        .bind(Utc::now())
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn upsert_value(&self, value: &GoodsAttributeValue) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO goods_attribute_value \
             (id,tenant_id,goods_id,definition_id,value,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7) \
             ON CONFLICT (tenant_id,goods_id,definition_id) DO UPDATE SET \
             value=EXCLUDED.value, updated_at=EXCLUDED.updated_at",
        )
        .bind(value.id.as_uuid())
        .bind(value.tenant_id.as_uuid())
        .bind(value.goods_id.as_uuid())
        .bind(value.definition_id.as_uuid())
        .bind(&value.value)
        .bind(value.created_at)
        .bind(value.updated_at)
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn find_value(
        &self,
        tenant_id: TenantId,
        goods_id: GoodsId,
        definition_id: AttributeDefinitionId,
    ) -> Result<Option<GoodsAttributeValue>, DomainError> {
        let row = sqlx::query(
            "SELECT id,tenant_id,goods_id,definition_id,value,created_at,updated_at \
             FROM goods_attribute_value \
             WHERE tenant_id=$1 AND goods_id=$2 AND definition_id=$3",
        )
        .bind(tenant_id.as_uuid())
        .bind(goods_id.as_uuid())
        .bind(definition_id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        row.map(|row| map_value(&row))
            .transpose()
            .map_err(Into::into)
    }

    async fn list_values(
        &self,
        tenant_id: TenantId,
        goods_id: GoodsId,
    ) -> Result<Vec<(AttributeDefinition, GoodsAttributeValue)>, DomainError> {
        let rows = sqlx::query(
            "SELECT id,tenant_id,goods_id,definition_id,value,created_at,updated_at \
             FROM goods_attribute_value WHERE tenant_id=$1 AND goods_id=$2",
        )
        .bind(tenant_id.as_uuid())
        .bind(goods_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            let value = map_value(&row)?;
            let definition = self
                .find_definition(tenant_id, value.definition_id)
                .await?
                .ok_or_else(|| DomainError::not_found("属性定义不存在"))?;
            result.push((definition, value));
        }
        Ok(result)
    }
}
