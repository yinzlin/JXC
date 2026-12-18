#![cfg(feature = "postgres")]

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::{AssertSqlSafe, FromRow, PgPool};

use jxc_domain::*;

use crate::error::InfraError;

pub struct PgPriceListRepository {
    pool: PgPool,
}

impl PgPriceListRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Debug, FromRow)]
struct ListRow {
    id: uuid::Uuid,
    tenant_id: uuid::Uuid,
    code: String,
    name: String,
    kind: String,
    partner_id: Option<uuid::Uuid>,
    partner_role: Option<String>,
    channel: Option<String>,
    priority: i32,
    effective_from: DateTime<Utc>,
    effective_to: Option<DateTime<Utc>>,
    active: bool,
    remark: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct ItemRow {
    id: uuid::Uuid,
    tenant_id: uuid::Uuid,
    price_list_id: uuid::Uuid,
    sku_id: uuid::Uuid,
    price: Decimal,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct CandidateRow {
    list_id: uuid::Uuid,
    code: String,
    name: String,
    partner_id: Option<uuid::Uuid>,
    partner_role: Option<String>,
    channel: Option<String>,
    priority: i32,
    effective_from: DateTime<Utc>,
    price: Decimal,
}

#[derive(Debug, FromRow)]
struct SnapshotRow {
    id: uuid::Uuid,
    tenant_id: uuid::Uuid,
    order_type: String,
    order_id: uuid::Uuid,
    line_id: uuid::Uuid,
    price_source: String,
    price_list_id: Option<uuid::Uuid>,
    price_list_code: Option<String>,
    price_list_name: Option<String>,
    rule: Option<String>,
    resolved_price: Decimal,
    resolved_at: DateTime<Utc>,
}

fn parse_role(value: Option<String>) -> Result<Option<PartnerRole>, InfraError> {
    value
        .map(|value| match value.as_str() {
            "supplier" => Ok(PartnerRole::Supplier),
            "customer" => Ok(PartnerRole::Customer),
            _ => Err(InfraError::message("无效往来单位角色")),
        })
        .transpose()
}

fn map_list(row: ListRow) -> Result<PriceList, InfraError> {
    let kind = PriceListKind::parse_code(&row.kind)
        .ok_or_else(|| InfraError::message("无效价格表类型"))?;
    Ok(PriceList {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        code: row.code,
        name: row.name,
        kind,
        partner_id: row.partner_id.map(Into::into),
        partner_role: parse_role(row.partner_role)?,
        channel: row.channel,
        priority: row.priority,
        effective_from: row.effective_from,
        effective_to: row.effective_to,
        active: row.active,
        remark: row.remark,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

fn map_item(row: ItemRow) -> Result<PriceListItem, InfraError> {
    Ok(PriceListItem {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        price_list_id: row.price_list_id.into(),
        sku_id: row.sku_id.into(),
        price: row.price,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

fn map_snapshot(row: SnapshotRow) -> Result<OrderPriceSnapshot, InfraError> {
    let order_type = PriceListKind::parse_code(&row.order_type)
        .ok_or_else(|| InfraError::message("无效订单价格快照类型"))?;
    let source =
        PriceSource::parse(&row.price_source).ok_or_else(|| InfraError::message("无效价格来源"))?;
    Ok(OrderPriceSnapshot {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        order_type,
        order_id: row.order_id,
        line_id: row.line_id,
        source,
        price_list_id: row.price_list_id.map(Into::into),
        price_list_code: row.price_list_code,
        price_list_name: row.price_list_name,
        rule: row.rule,
        resolved_price: row.resolved_price,
        resolved_at: row.resolved_at,
    })
}

#[async_trait]
impl PriceListRepository for PgPriceListRepository {
    async fn create_list(&self, list: &PriceList) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO price_list \
             (id,tenant_id,code,name,kind,partner_id,partner_role,channel,priority, \
              effective_from,effective_to,active,remark,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)",
        )
        .bind(list.id.as_uuid())
        .bind(list.tenant_id.as_uuid())
        .bind(&list.code)
        .bind(&list.name)
        .bind(list.kind.as_str())
        .bind(list.partner_id.map(|id| id.as_uuid()))
        .bind(list.partner_role.map(|role| role.as_str()))
        .bind(&list.channel)
        .bind(list.priority)
        .bind(list.effective_from)
        .bind(list.effective_to)
        .bind(list.active)
        .bind(&list.remark)
        .bind(list.created_at)
        .bind(list.updated_at)
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn update_list(&self, list: &PriceList) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE price_list SET name=$3,partner_id=$4,partner_role=$5,channel=$6, \
             priority=$7,effective_from=$8,effective_to=$9,active=$10,remark=$11,updated_at=$12 \
             WHERE tenant_id=$1 AND id=$2",
        )
        .bind(list.tenant_id.as_uuid())
        .bind(list.id.as_uuid())
        .bind(&list.name)
        .bind(list.partner_id.map(|id| id.as_uuid()))
        .bind(list.partner_role.map(|role| role.as_str()))
        .bind(&list.channel)
        .bind(list.priority)
        .bind(list.effective_from)
        .bind(list.effective_to)
        .bind(list.active)
        .bind(&list.remark)
        .bind(list.updated_at)
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn delete_list(&self, tenant_id: TenantId, id: PriceListId) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        sqlx::query("DELETE FROM price_list_item WHERE tenant_id=$1 AND price_list_id=$2")
            .bind(tenant_id.as_uuid())
            .bind(id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        sqlx::query("DELETE FROM price_list WHERE tenant_id=$1 AND id=$2")
            .bind(tenant_id.as_uuid())
            .bind(id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn find_list(
        &self,
        tenant_id: TenantId,
        id: PriceListId,
    ) -> Result<Option<PriceList>, DomainError> {
        let row: Option<ListRow> = sqlx::query_as(AssertSqlSafe(
            "SELECT id,tenant_id,code,name,kind,partner_id,partner_role,channel,priority, \
             effective_from,effective_to,active,remark,created_at,updated_at \
             FROM price_list WHERE tenant_id=$1 AND id=$2",
        ))
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        row.map(map_list).transpose().map_err(Into::into)
    }

    async fn find_list_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<PriceList>, DomainError> {
        let row: Option<ListRow> = sqlx::query_as(AssertSqlSafe(
            "SELECT id,tenant_id,code,name,kind,partner_id,partner_role,channel,priority, \
             effective_from,effective_to,active,remark,created_at,updated_at \
             FROM price_list WHERE tenant_id=$1 AND code=$2",
        ))
        .bind(tenant_id.as_uuid())
        .bind(code)
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        row.map(map_list).transpose().map_err(Into::into)
    }

    async fn list_lists(
        &self,
        tenant_id: TenantId,
        kind: Option<PriceListKind>,
        active: Option<bool>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<PriceList>, DomainError> {
        let kind = kind.map(|value| value.as_str().to_string());
        let total: i64 = sqlx::query_scalar(AssertSqlSafe(
            "SELECT COUNT(*) FROM price_list WHERE tenant_id=$1 \
             AND ($2::text IS NULL OR kind=$2) AND ($3::boolean IS NULL OR active=$3)",
        ))
        .bind(tenant_id.as_uuid())
        .bind(&kind)
        .bind(active)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let rows: Vec<ListRow> = sqlx::query_as(AssertSqlSafe(
            "SELECT id,tenant_id,code,name,kind,partner_id,partner_role,channel,priority, \
             effective_from,effective_to,active,remark,created_at,updated_at \
             FROM price_list WHERE tenant_id=$1 AND ($2::text IS NULL OR kind=$2) \
             AND ($3::boolean IS NULL OR active=$3) \
             ORDER BY priority DESC, code LIMIT $4 OFFSET $5",
        ))
        .bind(tenant_id.as_uuid())
        .bind(&kind)
        .bind(active)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(Page {
            items: rows.into_iter().map(map_list).collect::<Result<_, _>>()?,
            total,
        })
    }

    async fn add_item(&self, item: &PriceListItem) -> Result<(), DomainError> {
        let price = Price6::from_decimal(item.price)?.to_decimal();
        sqlx::query(
            "INSERT INTO price_list_item \
             (id,tenant_id,price_list_id,sku_id,price,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(item.id.as_uuid())
        .bind(item.tenant_id.as_uuid())
        .bind(item.price_list_id.as_uuid())
        .bind(item.sku_id.as_uuid())
        .bind(price)
        .bind(item.created_at)
        .bind(item.updated_at)
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn delete_item(
        &self,
        tenant_id: TenantId,
        id: PriceListItemId,
    ) -> Result<(), DomainError> {
        sqlx::query("DELETE FROM price_list_item WHERE tenant_id=$1 AND id=$2")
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
        list_id: PriceListId,
    ) -> Result<Vec<PriceListItem>, DomainError> {
        let rows: Vec<ItemRow> = sqlx::query_as(AssertSqlSafe(
            "SELECT id,tenant_id,price_list_id,sku_id,price,created_at,updated_at \
             FROM price_list_item WHERE tenant_id=$1 AND price_list_id=$2 ORDER BY sku_id",
        ))
        .bind(tenant_id.as_uuid())
        .bind(list_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.into_iter()
            .map(map_item)
            .collect::<Result<_, _>>()
            .map_err(Into::into)
    }

    async fn resolve_candidates(
        &self,
        query: &PriceListQuery,
    ) -> Result<Vec<PriceCandidate>, DomainError> {
        let rows: Vec<CandidateRow> = sqlx::query_as(AssertSqlSafe(
            "SELECT l.id AS list_id, l.code AS code, l.name AS name, \
                    l.partner_id AS partner_id, l.partner_role AS partner_role, \
                    l.channel AS channel, l.priority AS priority, \
                    l.effective_from AS effective_from, li.price AS price \
             FROM price_list l JOIN price_list_item li \
               ON li.tenant_id=l.tenant_id AND li.price_list_id=l.id \
             WHERE l.tenant_id=$1 AND l.kind=$2 AND l.active=TRUE AND li.sku_id=$3 \
               AND (l.partner_id IS NULL OR l.partner_id=$4) \
               AND (l.partner_role IS NULL OR l.partner_role=$5) \
               AND (($6::text IS NULL AND l.channel IS NULL) \
                    OR ($6::text IS NOT NULL AND (l.channel IS NULL OR l.channel=$6))) \
               AND l.effective_from<=$7 AND (l.effective_to IS NULL OR l.effective_to>=$7) \
             UNION ALL \
             SELECT ps.id AS list_id, 'LEGACY-' || substr(ps.id::text,1,8) AS code, \
                    '遗留价格策略'::text AS name, ps.partner_id AS partner_id, \
                    ps.partner_role AS partner_role, NULL::text AS channel, 0 AS priority, \
                    ps.effective_from AS effective_from, ps.price AS price \
             FROM price_strategies ps \
             LEFT JOIN product_sku_bindings b \
               ON b.tenant_id=ps.tenant_id AND b.product_id=ps.product_id \
             WHERE ps.tenant_id=$1 AND ps.kind=$2 AND ps.active=TRUE \
               AND COALESCE(ps.sku_id, b.sku_id)=$3 \
               AND (ps.partner_id IS NULL OR ps.partner_id=$4) \
               AND (ps.partner_role IS NULL OR ps.partner_role=$5) \
               AND ps.effective_from<=$7 AND (ps.effective_to IS NULL OR ps.effective_to>=$7)",
        ))
        .bind(query.tenant_id.as_uuid())
        .bind(query.kind.as_str())
        .bind(query.sku_id.as_uuid())
        .bind(Some(query.partner_id.as_uuid()))
        .bind(Some(query.partner_role.as_str()))
        .bind(&query.channel)
        .bind(query.at)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            result.push(PriceCandidate {
                list_id: row.list_id.into(),
                code: row.code,
                name: row.name,
                partner_id: row.partner_id.map(Into::into),
                partner_role: parse_role(row.partner_role)?,
                channel: row.channel,
                priority: row.priority,
                effective_from: row.effective_from,
                price: row.price,
            });
        }
        Ok(result)
    }

    async fn save_order_price_snapshot(
        &self,
        snapshot: &OrderPriceSnapshot,
    ) -> Result<(), DomainError> {
        let resolved = Price6::from_decimal(snapshot.resolved_price)?.to_decimal();
        sqlx::query(
            "INSERT INTO order_price_snapshot \
             (id,tenant_id,order_type,order_id,line_id,price_source,price_list_id, \
              price_list_code,price_list_name,rule,resolved_price,resolved_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) \
             ON CONFLICT (tenant_id,order_type,line_id) DO UPDATE SET \
               price_source=EXCLUDED.price_source, price_list_id=EXCLUDED.price_list_id, \
               price_list_code=EXCLUDED.price_list_code, \
               price_list_name=EXCLUDED.price_list_name, rule=EXCLUDED.rule, \
               resolved_price=EXCLUDED.resolved_price, resolved_at=EXCLUDED.resolved_at",
        )
        .bind(snapshot.id.as_uuid())
        .bind(snapshot.tenant_id.as_uuid())
        .bind(snapshot.order_type.as_str())
        .bind(snapshot.order_id)
        .bind(snapshot.line_id)
        .bind(snapshot.source.as_str())
        .bind(snapshot.price_list_id.map(|id| id.as_uuid()))
        .bind(&snapshot.price_list_code)
        .bind(&snapshot.price_list_name)
        .bind(&snapshot.rule)
        .bind(resolved)
        .bind(snapshot.resolved_at)
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn order_price_snapshots(
        &self,
        tenant_id: TenantId,
        order_type: PriceListKind,
        order_id: uuid::Uuid,
    ) -> Result<Vec<OrderPriceSnapshot>, DomainError> {
        let rows: Vec<SnapshotRow> = sqlx::query_as(AssertSqlSafe(
            "SELECT id,tenant_id,order_type,order_id,line_id,price_source,price_list_id, \
             price_list_code,price_list_name,rule,resolved_price,resolved_at \
             FROM order_price_snapshot WHERE tenant_id=$1 AND order_type=$2 AND order_id=$3",
        ))
        .bind(tenant_id.as_uuid())
        .bind(order_type.as_str())
        .bind(order_id)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.into_iter()
            .map(map_snapshot)
            .collect::<Result<_, _>>()
            .map_err(Into::into)
    }
}
