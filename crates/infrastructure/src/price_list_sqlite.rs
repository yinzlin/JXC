#![cfg(feature = "sqlite")]

use async_trait::async_trait;
use rust_decimal::Decimal;
use sqlx::SqlitePool;

use jxc_domain::*;

use crate::{error::InfraError, sqlite::support};

pub struct SqlitePriceListRepository {
    pool: SqlitePool,
}

impl SqlitePriceListRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

fn map_list(row: &sqlx::sqlite::SqliteRow) -> Result<PriceList, InfraError> {
    let kind = PriceListKind::parse_code(&support::text(row, "kind")?)
        .ok_or_else(|| InfraError::message("无效价格表类型"))?;
    let partner_role = support::optional_text(row, "partner_role")?
        .map(|value| match value.as_str() {
            "supplier" => Ok(PartnerRole::Supplier),
            "customer" => Ok(PartnerRole::Customer),
            _ => Err(InfraError::message("无效往来单位角色")),
        })
        .transpose()?;
    Ok(PriceList {
        id: support::uuid(row, "id")?.into(),
        tenant_id: support::uuid(row, "tenant_id")?.into(),
        code: support::text(row, "code")?,
        name: support::text(row, "name")?,
        kind,
        partner_id: support::optional_uuid(row, "partner_id")?.map(Into::into),
        partner_role,
        channel: support::optional_text(row, "channel")?,
        priority: support::integer(row, "priority")? as i32,
        effective_from: support::datetime(row, "effective_from")?,
        effective_to: support::optional_datetime(row, "effective_to")?,
        active: support::boolean(row, "active")?,
        remark: support::optional_text(row, "remark")?,
        created_at: support::datetime(row, "created_at")?,
        updated_at: support::datetime(row, "updated_at")?,
    })
}

fn map_item(row: &sqlx::sqlite::SqliteRow) -> Result<PriceListItem, InfraError> {
    let raw = support::integer(row, "price")?;
    Ok(PriceListItem {
        id: support::uuid(row, "id")?.into(),
        tenant_id: support::uuid(row, "tenant_id")?.into(),
        price_list_id: support::uuid(row, "price_list_id")?.into(),
        sku_id: support::uuid(row, "sku_id")?.into(),
        price: Price6::from_raw(raw).to_decimal(),
        created_at: support::datetime(row, "created_at")?,
        updated_at: support::datetime(row, "updated_at")?,
    })
}

fn map_snapshot(row: &sqlx::sqlite::SqliteRow) -> Result<OrderPriceSnapshot, InfraError> {
    let order_type = PriceListKind::parse_code(&support::text(row, "order_type")?)
        .ok_or_else(|| InfraError::message("无效订单价格快照类型"))?;
    let source = PriceSource::parse(&support::text(row, "price_source")?)
        .ok_or_else(|| InfraError::message("无效价格来源"))?;
    Ok(OrderPriceSnapshot {
        id: support::uuid(row, "id")?.into(),
        tenant_id: support::uuid(row, "tenant_id")?.into(),
        order_type,
        order_id: support::uuid(row, "order_id")?,
        line_id: support::uuid(row, "line_id")?,
        source,
        price_list_id: support::optional_uuid(row, "price_list_id")?.map(Into::into),
        price_list_code: support::optional_text(row, "price_list_code")?,
        price_list_name: support::optional_text(row, "price_list_name")?,
        rule: support::optional_text(row, "rule")?,
        resolved_price: Price6::from_raw(support::integer(row, "resolved_price")?).to_decimal(),
        resolved_at: support::datetime(row, "resolved_at")?,
    })
}

fn price_raw(price: Decimal) -> Result<i64, InfraError> {
    Ok(Price6::from_decimal(price)?.raw())
}

#[async_trait]
impl PriceListRepository for SqlitePriceListRepository {
    async fn create_list(&self, list: &PriceList) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO price_list \
             (id,tenant_id,code,name,kind,partner_id,partner_role,channel,priority, \
              effective_from,effective_to,active,remark,created_at,updated_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
        )
        .bind(list.id.as_uuid().to_string())
        .bind(list.tenant_id.as_uuid().to_string())
        .bind(&list.code)
        .bind(&list.name)
        .bind(list.kind.as_str())
        .bind(list.partner_id.map(|id| id.as_uuid().to_string()))
        .bind(list.partner_role.map(|role| role.as_str()))
        .bind(&list.channel)
        .bind(list.priority)
        .bind(support::timestamp(list.effective_from))
        .bind(list.effective_to.map(support::timestamp))
        .bind(i64::from(list.active))
        .bind(&list.remark)
        .bind(support::timestamp(list.created_at))
        .bind(support::timestamp(list.updated_at))
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn update_list(&self, list: &PriceList) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE price_list SET name=?3,partner_id=?4,partner_role=?5,channel=?6, \
             priority=?7,effective_from=?8,effective_to=?9,active=?10,remark=?11,updated_at=?12 \
             WHERE tenant_id=?1 AND id=?2",
        )
        .bind(list.tenant_id.as_uuid().to_string())
        .bind(list.id.as_uuid().to_string())
        .bind(&list.name)
        .bind(list.partner_id.map(|id| id.as_uuid().to_string()))
        .bind(list.partner_role.map(|role| role.as_str()))
        .bind(&list.channel)
        .bind(list.priority)
        .bind(support::timestamp(list.effective_from))
        .bind(list.effective_to.map(support::timestamp))
        .bind(i64::from(list.active))
        .bind(&list.remark)
        .bind(support::timestamp(list.updated_at))
        .execute(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(())
    }

    async fn delete_list(&self, tenant_id: TenantId, id: PriceListId) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        sqlx::query("DELETE FROM price_list_item WHERE tenant_id=?1 AND price_list_id=?2")
            .bind(tenant_id.as_uuid().to_string())
            .bind(id.as_uuid().to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        sqlx::query("DELETE FROM price_list WHERE tenant_id=?1 AND id=?2")
            .bind(tenant_id.as_uuid().to_string())
            .bind(id.as_uuid().to_string())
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
        let row = sqlx::query(
            "SELECT id,tenant_id,code,name,kind,partner_id,partner_role,channel,priority, \
             effective_from,effective_to,active,remark,created_at,updated_at \
             FROM price_list WHERE tenant_id=?1 AND id=?2",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(id.as_uuid().to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        row.map(|row| map_list(&row))
            .transpose()
            .map_err(Into::into)
    }

    async fn find_list_by_code(
        &self,
        tenant_id: TenantId,
        code: &str,
    ) -> Result<Option<PriceList>, DomainError> {
        let row = sqlx::query(
            "SELECT id,tenant_id,code,name,kind,partner_id,partner_role,channel,priority, \
             effective_from,effective_to,active,remark,created_at,updated_at \
             FROM price_list WHERE tenant_id=?1 AND code=?2",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(code)
        .fetch_optional(&self.pool)
        .await
        .map_err(InfraError::from)?;
        row.map(|row| map_list(&row))
            .transpose()
            .map_err(Into::into)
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
        let active = active.map(i64::from);
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM price_list WHERE tenant_id=?1 \
             AND (?2 IS NULL OR kind=?2) AND (?3 IS NULL OR active=?3)",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(&kind)
        .bind(active)
        .fetch_one(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let rows = sqlx::query(
            "SELECT id,tenant_id,code,name,kind,partner_id,partner_role,channel,priority, \
             effective_from,effective_to,active,remark,created_at,updated_at \
             FROM price_list WHERE tenant_id=?1 AND (?2 IS NULL OR kind=?2) \
             AND (?3 IS NULL OR active=?3) ORDER BY priority DESC, code LIMIT ?4 OFFSET ?5",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(&kind)
        .bind(active)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        Ok(Page {
            items: rows.iter().map(map_list).collect::<Result<_, _>>()?,
            total,
        })
    }

    async fn add_item(&self, item: &PriceListItem) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO price_list_item \
             (id,tenant_id,price_list_id,sku_id,price,created_at,updated_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
        )
        .bind(item.id.as_uuid().to_string())
        .bind(item.tenant_id.as_uuid().to_string())
        .bind(item.price_list_id.as_uuid().to_string())
        .bind(item.sku_id.as_uuid().to_string())
        .bind(price_raw(item.price)?)
        .bind(support::timestamp(item.created_at))
        .bind(support::timestamp(item.updated_at))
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
        sqlx::query("DELETE FROM price_list_item WHERE tenant_id=?1 AND id=?2")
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
        list_id: PriceListId,
    ) -> Result<Vec<PriceListItem>, DomainError> {
        let rows = sqlx::query(
            "SELECT id,tenant_id,price_list_id,sku_id,price,created_at,updated_at \
             FROM price_list_item WHERE tenant_id=?1 AND price_list_id=?2 ORDER BY sku_id",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(list_id.as_uuid().to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.iter()
            .map(map_item)
            .collect::<Result<_, _>>()
            .map_err(Into::into)
    }

    async fn resolve_candidates(
        &self,
        query: &PriceListQuery,
    ) -> Result<Vec<PriceCandidate>, DomainError> {
        let rows = sqlx::query(
            "SELECT l.id AS list_id, l.code AS code, l.name AS name, \
                    l.partner_id AS partner_id, l.partner_role AS partner_role, \
                    l.channel AS channel, l.priority AS priority, \
                    l.effective_from AS effective_from, li.price AS price \
             FROM price_list l JOIN price_list_item li \
               ON li.tenant_id=l.tenant_id AND li.price_list_id=l.id \
             WHERE l.tenant_id=?1 AND l.kind=?2 AND l.active=1 AND li.sku_id=?3 \
               AND (l.partner_id IS NULL OR l.partner_id=?4) \
               AND (l.partner_role IS NULL OR l.partner_role=?5) \
               AND ((?6 IS NULL AND l.channel IS NULL) \
                    OR (?6 IS NOT NULL AND (l.channel IS NULL OR l.channel=?6))) \
               AND l.effective_from<=?7 AND (l.effective_to IS NULL OR l.effective_to>=?7) \
             UNION ALL \
             SELECT ps.id AS list_id, 'LEGACY-' || substr(ps.id,1,8) AS code, \
                    '遗留价格策略' AS name, ps.partner_id AS partner_id, \
                    ps.partner_role AS partner_role, NULL AS channel, 0 AS priority, \
                    ps.effective_from AS effective_from, \
                    CAST(ROUND(CAST(ps.price AS REAL)*1000000) AS INTEGER) AS price \
             FROM price_strategies ps \
             LEFT JOIN product_sku_bindings b \
               ON b.tenant_id=ps.tenant_id AND b.product_id=ps.product_id \
             WHERE ps.tenant_id=?1 AND ps.kind=?2 AND ps.active=1 \
               AND COALESCE(ps.sku_id, b.sku_id)=?3 \
               AND (ps.partner_id IS NULL OR ps.partner_id=?4) \
               AND (ps.partner_role IS NULL OR ps.partner_role=?5) \
               AND ps.effective_from<=?7 AND (ps.effective_to IS NULL OR ps.effective_to>=?7)",
        )
        .bind(query.tenant_id.as_uuid().to_string())
        .bind(query.kind.as_str())
        .bind(query.sku_id.as_uuid().to_string())
        .bind(Some(query.partner_id.as_uuid().to_string()))
        .bind(Some(query.partner_role.as_str()))
        .bind(&query.channel)
        .bind(support::timestamp(query.at))
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            let role = support::optional_text(&row, "partner_role")?
                .map(|value| match value.as_str() {
                    "supplier" => Ok(PartnerRole::Supplier),
                    "customer" => Ok(PartnerRole::Customer),
                    _ => Err(InfraError::message("无效往来单位角色")),
                })
                .transpose()?;
            result.push(PriceCandidate {
                list_id: support::uuid(&row, "list_id")?.into(),
                code: support::text(&row, "code")?,
                name: support::text(&row, "name")?,
                partner_id: support::optional_uuid(&row, "partner_id")?.map(Into::into),
                partner_role: role,
                channel: support::optional_text(&row, "channel")?,
                priority: support::integer(&row, "priority")? as i32,
                effective_from: support::datetime(&row, "effective_from")?,
                price: Price6::from_raw(support::integer(&row, "price")?).to_decimal(),
            });
        }
        Ok(result)
    }

    async fn save_order_price_snapshot(
        &self,
        snapshot: &OrderPriceSnapshot,
    ) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO order_price_snapshot \
             (id,tenant_id,order_type,order_id,line_id,price_source,price_list_id, \
              price_list_code,price_list_name,rule,resolved_price,resolved_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) \
             ON CONFLICT (tenant_id,order_type,line_id) DO UPDATE SET \
               price_source=excluded.price_source, price_list_id=excluded.price_list_id, \
               price_list_code=excluded.price_list_code, price_list_name=excluded.price_list_name, \
               rule=excluded.rule, resolved_price=excluded.resolved_price, \
               resolved_at=excluded.resolved_at",
        )
        .bind(snapshot.id.as_uuid().to_string())
        .bind(snapshot.tenant_id.as_uuid().to_string())
        .bind(snapshot.order_type.as_str())
        .bind(snapshot.order_id.to_string())
        .bind(snapshot.line_id.to_string())
        .bind(snapshot.source.as_str())
        .bind(snapshot.price_list_id.map(|id| id.as_uuid().to_string()))
        .bind(&snapshot.price_list_code)
        .bind(&snapshot.price_list_name)
        .bind(&snapshot.rule)
        .bind(price_raw(snapshot.resolved_price)?)
        .bind(support::timestamp(snapshot.resolved_at))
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
        let rows = sqlx::query(
            "SELECT id,tenant_id,order_type,order_id,line_id,price_source,price_list_id, \
             price_list_code,price_list_name,rule,resolved_price,resolved_at \
             FROM order_price_snapshot WHERE tenant_id=?1 AND order_type=?2 AND order_id=?3",
        )
        .bind(tenant_id.as_uuid().to_string())
        .bind(order_type.as_str())
        .bind(order_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(InfraError::from)?;
        rows.iter()
            .map(map_snapshot)
            .collect::<Result<_, _>>()
            .map_err(Into::into)
    }
}
