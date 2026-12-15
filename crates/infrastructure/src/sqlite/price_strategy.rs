use async_trait::async_trait;
use sqlx::{AssertSqlSafe, QueryBuilder, SqlitePool};

use jxc_domain::*;

use crate::{
    error::{InfraError, database_to_domain},
    sqlite::support::{
        boolean, datetime, decimal, optional_datetime, optional_text, optional_uuid, text,
        timestamp, uuid,
    },
};

const COLUMNS: &str = "id, tenant_id, kind, product_id, sku_id, partner_id, partner_role, price, effective_from, effective_to, remark, active, created_at, updated_at";

pub(super) fn map_strategy(row: &sqlx::sqlite::SqliteRow) -> Result<PriceStrategy, InfraError> {
    let kind_str = text(row, "kind")?;
    let kind = PriceStrategyKind::parse_code(&kind_str)
        .ok_or_else(|| InfraError::message(format!("无效价格策略类型: {kind_str}")))?;
    let partner_role = optional_text(row, "partner_role")?
        .map(|r| match r.as_str() {
            "customer" => Ok(PartnerRole::Customer),
            "supplier" => Ok(PartnerRole::Supplier),
            _ => Err(InfraError::message(format!("无效往来单位角色: {r}"))),
        })
        .transpose()?;
    Ok(PriceStrategy {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        kind,
        product_id: uuid(row, "product_id")?.into(),
        sku_id: optional_uuid(row, "sku_id")?.map(Into::into),
        partner_id: optional_uuid(row, "partner_id")?.map(Into::into),
        partner_role,
        price: decimal(row, "price")?,
        effective_from: datetime(row, "effective_from")?,
        effective_to: optional_datetime(row, "effective_to")?,
        remark: optional_text(row, "remark")?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub struct SqlitePriceStrategyRepository {
    pool: SqlitePool,
}

impl SqlitePriceStrategyRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PriceStrategyRepository for SqlitePriceStrategyRepository {
    async fn create(&self, strategy: &PriceStrategy) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO price_strategies (id, tenant_id, kind, product_id, partner_id, partner_role, price, effective_from, effective_to, remark, active, created_at, updated_at, sku_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,(SELECT b.sku_id FROM product_sku_bindings b WHERE b.tenant_id=?2 AND b.product_id=?4))"
        )
        .bind(strategy.id.to_string())
        .bind(strategy.tenant_id.to_string())
        .bind(strategy.kind.as_str())
        .bind(strategy.product_id.to_string())
        .bind(strategy.partner_id.map(|p| p.to_string()))
        .bind(strategy.partner_role.map(|r| r.as_str()))
        .bind(strategy.price.to_string())
        .bind(timestamp(strategy.effective_from))
        .bind(strategy.effective_to.map(timestamp))
        .bind(strategy.remark.clone())
        .bind(i64::from(strategy.active))
        .bind(timestamp(strategy.created_at))
        .bind(timestamp(strategy.updated_at))
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }

    async fn update(&self, strategy: &PriceStrategy) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE price_strategies SET price=?1, effective_from=?2, effective_to=?3, remark=?4, active=?5, updated_at=?6 WHERE tenant_id=?7 AND id=?8"
        )
        .bind(strategy.price.to_string())
        .bind(timestamp(strategy.effective_from))
        .bind(strategy.effective_to.map(timestamp))
        .bind(strategy.remark.clone())
        .bind(i64::from(strategy.active))
        .bind(timestamp(strategy.updated_at))
        .bind(strategy.tenant_id.to_string())
        .bind(strategy.id.to_string())
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }

    async fn delete(&self, tenant_id: TenantId, id: PriceStrategyId) -> Result<(), DomainError> {
        sqlx::query("DELETE FROM price_strategies WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.to_string())
            .bind(id.to_string())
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
        let row = sqlx::query(AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM price_strategies WHERE tenant_id=?1 AND id=?2"
        )))
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(|r| map_strategy(&r).map_err(|e: InfraError| -> DomainError { e.into() }))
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
        let mut count_qb =
            QueryBuilder::new("SELECT COUNT(*) FROM price_strategies WHERE tenant_id=");
        count_qb.push_bind(tenant_id.to_string());
        if let Some(k) = kind {
            count_qb.push(" AND kind=").push_bind(k.as_str());
        }
        if let Some(pid) = product_id {
            count_qb.push(" AND product_id=").push_bind(pid.to_string());
        }
        if let Some(id) = sku_id {
            count_qb.push(" AND sku_id=").push_bind(id.to_string());
        }
        if let Some(pid) = partner_id {
            count_qb.push(" AND partner_id=").push_bind(pid.to_string());
        }
        let total: i64 = count_qb
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;

        let mut list_qb = QueryBuilder::new(format!(
            "SELECT {COLUMNS} FROM price_strategies WHERE tenant_id="
        ));
        list_qb.push_bind(tenant_id.to_string());
        if let Some(k) = kind {
            list_qb.push(" AND kind=").push_bind(k.as_str());
        }
        if let Some(pid) = product_id {
            list_qb.push(" AND product_id=").push_bind(pid.to_string());
        }
        if let Some(id) = sku_id {
            list_qb.push(" AND sku_id=").push_bind(id.to_string());
        }
        if let Some(pid) = partner_id {
            list_qb.push(" AND partner_id=").push_bind(pid.to_string());
        }
        list_qb
            .push(" ORDER BY created_at DESC LIMIT ")
            .push_bind(pagination.limit);
        list_qb.push(" OFFSET ").push_bind(pagination.offset);

        let rows = list_qb
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .iter()
            .map(|r| map_strategy(r).map_err(|e: InfraError| -> DomainError { e.into() }))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Page { items, total })
    }
}
