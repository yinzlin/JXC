//! PostgreSQL 价格策略仓储与写入端口实现。
//! 与 SQLite 侧 `sqlite/price_strategy.rs` + `sqlite/write.rs` 行为对齐：
//! 读侧按 tenant_id 隔离，写侧在单事务内用幂等键占位后写入。

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::{AssertSqlSafe, FromRow, PgConnection, PgPool, Postgres, QueryBuilder};
use uuid::Uuid;

use jxc_application::{AppError, PriceStrategyWritePort};
use jxc_domain::{
    DomainError, MasterDataAuditOperation, MasterDataAuditTargetType, Page, Pagination, PartnerId,
    PartnerRole, PriceStrategy, PriceStrategyId, PriceStrategyKind, PriceStrategyRepository,
    ProductId, SkuId, TenantId, UserId,
};

use crate::{
    error::{InfraError, database_to_domain},
    master_data_audit_pg::append_snapshot_audit,
    write::reserve_idempotency,
};

const COLUMNS: &str = "id, tenant_id, kind, product_id, sku_id, partner_id, partner_role, price, effective_from, effective_to, remark, active, created_at, updated_at";

#[derive(Debug, FromRow)]
struct PriceStrategyRow {
    id: Uuid,
    tenant_id: Uuid,
    kind: String,
    product_id: Uuid,
    sku_id: Option<Uuid>,
    partner_id: Option<Uuid>,
    partner_role: Option<String>,
    price: Decimal,
    effective_from: DateTime<Utc>,
    effective_to: Option<DateTime<Utc>>,
    remark: Option<String>,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<PriceStrategyRow> for PriceStrategy {
    type Error = InfraError;

    fn try_from(row: PriceStrategyRow) -> Result<Self, Self::Error> {
        let kind = PriceStrategyKind::from_str(&row.kind)
            .ok_or_else(|| InfraError::message(format!("无效价格策略类型: {}", row.kind)))?;
        let partner_role = row
            .partner_role
            .as_deref()
            .map(|role| match role {
                "customer" => Ok(PartnerRole::Customer),
                "supplier" => Ok(PartnerRole::Supplier),
                other => Err(InfraError::message(format!("无效往来单位角色: {other}"))),
            })
            .transpose()?;
        Ok(Self {
            id: row.id.into(),
            tenant_id: row.tenant_id.into(),
            kind,
            product_id: row.product_id.into(),
            sku_id: row.sku_id.map(Into::into),
            partner_id: row.partner_id.map(Into::into),
            partner_role,
            price: row.price,
            effective_from: row.effective_from,
            effective_to: row.effective_to,
            remark: row.remark,
            active: row.active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

pub struct PgPriceStrategyRepository {
    pool: PgPool,
}

impl PgPriceStrategyRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PriceStrategyRepository for PgPriceStrategyRepository {
    async fn create(&self, strategy: &PriceStrategy) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO price_strategies (id, tenant_id, kind, product_id, partner_id, partner_role, price, effective_from, effective_to, remark, active, created_at, updated_at, sku_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,(SELECT b.sku_id FROM product_sku_bindings b WHERE b.tenant_id=$2 AND b.product_id=$4))",
        )
        .bind(strategy.id.as_uuid())
        .bind(strategy.tenant_id.as_uuid())
        .bind(strategy.kind.as_str())
        .bind(strategy.product_id.as_uuid())
        .bind(strategy.partner_id.map(|id| id.as_uuid()))
        .bind(strategy.partner_role.map(|role| role.as_str()))
        .bind(strategy.price)
        .bind(strategy.effective_from)
        .bind(strategy.effective_to)
        .bind(&strategy.remark)
        .bind(strategy.active)
        .bind(strategy.created_at)
        .bind(strategy.updated_at)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }

    async fn update(&self, strategy: &PriceStrategy) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE price_strategies SET price=$1, effective_from=$2, effective_to=$3, remark=$4, active=$5, updated_at=$6 WHERE tenant_id=$7 AND id=$8",
        )
        .bind(strategy.price)
        .bind(strategy.effective_from)
        .bind(strategy.effective_to)
        .bind(&strategy.remark)
        .bind(strategy.active)
        .bind(strategy.updated_at)
        .bind(strategy.tenant_id.as_uuid())
        .bind(strategy.id.as_uuid())
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }

    async fn delete(&self, tenant_id: TenantId, id: PriceStrategyId) -> Result<(), DomainError> {
        sqlx::query("DELETE FROM price_strategies WHERE tenant_id=$1 AND id=$2")
            .bind(tenant_id.as_uuid())
            .bind(id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(())
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: PriceStrategyId,
    ) -> Result<Option<PriceStrategy>, DomainError> {
        let row = sqlx::query_as::<_, PriceStrategyRow>(AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM price_strategies WHERE tenant_id=$1 AND id=$2"
        )))
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(|row| row.try_into().map_err(DomainError::from))
            .transpose()
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        kind: Option<PriceStrategyKind>,
        product_id: Option<ProductId>,
        sku_id: Option<SkuId>,
        partner_id: Option<PartnerId>,
        pagination: Pagination,
    ) -> Result<Page<PriceStrategy>, DomainError> {
        let mut count =
            QueryBuilder::<Postgres>::new("SELECT COUNT(*) FROM price_strategies WHERE tenant_id=");
        count.push_bind(tenant_id.as_uuid());
        if let Some(kind) = kind {
            count.push(" AND kind=").push_bind(kind.as_str());
        }
        if let Some(product_id) = product_id {
            count
                .push(" AND product_id=")
                .push_bind(product_id.as_uuid());
        }
        if let Some(id) = sku_id {
            count.push(" AND sku_id=").push_bind(id.as_uuid());
        }
        if let Some(partner_id) = partner_id {
            count
                .push(" AND partner_id=")
                .push_bind(partner_id.as_uuid());
        }
        let total: i64 = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;

        let mut query = QueryBuilder::<Postgres>::new(format!(
            "SELECT {COLUMNS} FROM price_strategies WHERE tenant_id="
        ));
        query.push_bind(tenant_id.as_uuid());
        if let Some(kind) = kind {
            query.push(" AND kind=").push_bind(kind.as_str());
        }
        if let Some(product_id) = product_id {
            query
                .push(" AND product_id=")
                .push_bind(product_id.as_uuid());
        }
        if let Some(id) = sku_id {
            query.push(" AND sku_id=").push_bind(id.as_uuid());
        }
        if let Some(partner_id) = partner_id {
            query
                .push(" AND partner_id=")
                .push_bind(partner_id.as_uuid());
        }
        query
            .push(" ORDER BY created_at DESC, id DESC LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);

        let rows = query
            .build_query_as::<PriceStrategyRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .into_iter()
            .map(|row| row.try_into().map_err(DomainError::from))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Page { items, total })
    }
}

pub struct PgPriceStrategyWriter {
    pool: PgPool,
}

impl PgPriceStrategyWriter {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

async fn load_strategy(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    id: PriceStrategyId,
) -> Result<Option<PriceStrategy>, InfraError> {
    let row = sqlx::query_as::<_, PriceStrategyRow>(AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM price_strategies WHERE tenant_id=$1 AND id=$2"
    )))
    .bind(tenant_id.as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(&mut *tx)
    .await?;
    row.map(TryInto::try_into).transpose()
}

async fn replayed_create_id(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    key: &str,
) -> Result<Option<Uuid>, InfraError> {
    let reference_id: Option<String> = sqlx::query_scalar(
        "SELECT reference_id FROM idempotency_records WHERE tenant_id=$1 AND idempotency_key=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(key)
    .fetch_optional(&mut *tx)
    .await?;
    reference_id
        .map(|value| {
            Uuid::parse_str(&value).map_err(|_| InfraError::message("幂等记录的引用 ID 无效"))
        })
        .transpose()
}

#[async_trait]
impl PriceStrategyWritePort for PgPriceStrategyWriter {
    async fn create_strategy(
        &self,
        strategy: &PriceStrategy,
        actor: UserId,
        key: &str,
    ) -> Result<PriceStrategy, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let inserted = reserve_idempotency(
            &mut tx,
            strategy.tenant_id,
            key,
            "price_strategy.create",
            "price_strategy",
            &strategy.id.to_string(),
        )
        .await?;
        if !inserted {
            let replay_id = replayed_create_id(&mut tx, strategy.tenant_id, key)
                .await?
                .ok_or_else(|| AppError::conflict("幂等记录不存在"))?;
            let saved = load_strategy(&mut tx, strategy.tenant_id, replay_id.into())
                .await?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他价格策略创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(saved);
        }
        sqlx::query(
            "INSERT INTO price_strategies (id, tenant_id, kind, product_id, partner_id, partner_role, price, effective_from, effective_to, remark, active, created_at, updated_at, sku_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,(SELECT b.sku_id FROM product_sku_bindings b WHERE b.tenant_id=$2 AND b.product_id=$4))",
        )
        .bind(strategy.id.as_uuid())
        .bind(strategy.tenant_id.as_uuid())
        .bind(strategy.kind.as_str())
        .bind(strategy.product_id.as_uuid())
        .bind(strategy.partner_id.map(|id| id.as_uuid()))
        .bind(strategy.partner_role.map(|role| role.as_str()))
        .bind(strategy.price)
        .bind(strategy.effective_from)
        .bind(strategy.effective_to)
        .bind(&strategy.remark)
        .bind(strategy.active)
        .bind(strategy.created_at)
        .bind(strategy.updated_at)
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        let saved = load_strategy(&mut *tx, strategy.tenant_id, strategy.id)
            .await?
            .ok_or_else(|| AppError::conflict("价格策略写入后无法读取"))?;
        append_snapshot_audit(
            &mut tx,
            None,
            Some(&saved),
            strategy.tenant_id,
            actor,
            MasterDataAuditOperation::Create,
            MasterDataAuditTargetType::PriceStrategy,
            strategy.id.as_uuid(),
            key,
            strategy.created_at,
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    async fn update_strategy(
        &self,
        strategy: &PriceStrategy,
        actor: UserId,
        key: &str,
    ) -> Result<PriceStrategy, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let inserted = reserve_idempotency(
            &mut tx,
            strategy.tenant_id,
            key,
            "price_strategy.update",
            "price_strategy",
            &strategy.id.to_string(),
        )
        .await?;
        if !inserted {
            let saved = load_strategy(&mut tx, strategy.tenant_id, strategy.id)
                .await?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他价格策略更新请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(saved);
        }
        let previous = load_strategy(&mut *tx, strategy.tenant_id, strategy.id)
            .await?
            .ok_or_else(|| DomainError::not_found("价格策略不存在"))?;
        let result = sqlx::query(
            "UPDATE price_strategies SET price=$1, effective_from=$2, effective_to=$3, remark=$4, active=$5, updated_at=$6 WHERE tenant_id=$7 AND id=$8",
        )
        .bind(strategy.price)
        .bind(strategy.effective_from)
        .bind(strategy.effective_to)
        .bind(&strategy.remark)
        .bind(strategy.active)
        .bind(strategy.updated_at)
        .bind(strategy.tenant_id.as_uuid())
        .bind(strategy.id.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("价格策略不存在").into());
        }
        let saved = load_strategy(&mut *tx, strategy.tenant_id, strategy.id)
            .await?
            .ok_or_else(|| AppError::conflict("价格策略更新后无法读取"))?;
        let operation = if previous.active && !saved.active {
            MasterDataAuditOperation::Deactivate
        } else if !previous.active && saved.active {
            MasterDataAuditOperation::Activate
        } else {
            MasterDataAuditOperation::Update
        };
        append_snapshot_audit(
            &mut tx,
            Some(&previous),
            Some(&saved),
            strategy.tenant_id,
            actor,
            operation,
            MasterDataAuditTargetType::PriceStrategy,
            strategy.id.as_uuid(),
            key,
            strategy.updated_at,
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(saved)
    }

    async fn delete_strategy(
        &self,
        tenant_id: TenantId,
        id: PriceStrategyId,
        actor: UserId,
        key: &str,
    ) -> Result<(), AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let inserted = reserve_idempotency(
            &mut tx,
            tenant_id,
            key,
            "price_strategy.delete",
            "price_strategy",
            &id.to_string(),
        )
        .await?;
        if !inserted {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(());
        }
        let previous = load_strategy(&mut *tx, tenant_id, id)
            .await?
            .ok_or_else(|| DomainError::not_found("价格策略不存在"))?;
        let result = sqlx::query("DELETE FROM price_strategies WHERE tenant_id=$1 AND id=$2")
            .bind(tenant_id.as_uuid())
            .bind(id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("价格策略不存在").into());
        }
        append_snapshot_audit(
            &mut tx,
            Some(&previous),
            None,
            tenant_id,
            actor,
            MasterDataAuditOperation::Delete,
            MasterDataAuditTargetType::PriceStrategy,
            id.as_uuid(),
            key,
            Utc::now(),
            &["created_at", "updated_at"],
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }
}
