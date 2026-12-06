use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::{FromRow, Postgres, QueryBuilder};
use uuid::Uuid;

use jxc_domain::*;

use crate::{error::database_to_domain, mapping::parse_movement_type};

fn push_pg_scope(
    query: &mut QueryBuilder<Postgres>,
    scope: &StockScope,
    requested_warehouse: Option<WarehouseId>,
) -> Result<bool, DomainError> {
    let Some(ids) = &scope.warehouse_ids else {
        return Ok(true);
    };
    if ids.is_empty() {
        return Ok(false);
    }
    if let Some(requested) = requested_warehouse
        && !ids.contains(&requested)
    {
        return Ok(false);
    }
    query.push(" AND warehouse_id IN (");
    let mut separated = query.separated(", ");
    for id in ids {
        separated.push_bind(id.as_uuid());
    }
    separated.push_unseparated(")");
    Ok(true)
}

#[derive(Debug, FromRow)]
struct StockBalanceRow {
    warehouse_id: Uuid,
    product_id: Uuid,
    quantity: Decimal,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct StockMovementRow {
    id: Uuid,
    tenant_id: Uuid,
    warehouse_id: Uuid,
    product_id: Uuid,
    movement_type: String,
    quantity: Decimal,
    input_quantity: Decimal,
    unit_id: Option<Uuid>,
    unit_name_snapshot: String,
    unit_factor: Decimal,
    balance_after: Decimal,
    reference_type: String,
    reference_id: String,
    note: Option<String>,
    created_at: DateTime<Utc>,
}

pub struct PgStockRepository {
    pool: sqlx::PgPool,
}

impl PgStockRepository {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl StockRepository for PgStockRepository {
    async fn list_balances(
        &self,
        tenant_id: TenantId,
        warehouse_id: Option<WarehouseId>,
        product_id: Option<ProductId>,
        scope: &StockScope,
        pagination: Pagination,
    ) -> Result<Page<StockBalance>, DomainError> {
        let mut count_query =
            QueryBuilder::<Postgres>::new("SELECT COUNT(*) FROM stock_balances WHERE tenant_id = ");
        count_query.push_bind(tenant_id.as_uuid());
        if let Some(warehouse_id) = warehouse_id {
            count_query
                .push(" AND warehouse_id = ")
                .push_bind(warehouse_id.as_uuid());
        }
        if let Some(product_id) = product_id {
            count_query
                .push(" AND product_id = ")
                .push_bind(product_id.as_uuid());
        }
        if !push_pg_scope(&mut count_query, scope, warehouse_id)? {
            return Ok(Page {
                items: Vec::new(),
                total: 0,
            });
        }
        let total: i64 = count_query
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;

        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT warehouse_id, product_id, quantity, updated_at FROM stock_balances WHERE tenant_id = ",
        );
        query.push_bind(tenant_id.as_uuid());
        if let Some(warehouse_id) = warehouse_id {
            query
                .push(" AND warehouse_id = ")
                .push_bind(warehouse_id.as_uuid());
        }
        if let Some(product_id) = product_id {
            query
                .push(" AND product_id = ")
                .push_bind(product_id.as_uuid());
        }
        push_pg_scope(&mut query, scope, warehouse_id)?;
        query
            .push(" ORDER BY updated_at DESC, product_id DESC LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build_query_as::<StockBalanceRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .into_iter()
            .map(|row| StockBalance {
                tenant_id,
                warehouse_id: row.warehouse_id.into(),
                product_id: row.product_id.into(),
                quantity: row.quantity,
                updated_at: row.updated_at,
            })
            .collect();
        Ok(Page { items, total })
    }

    async fn list_movements(
        &self,
        tenant_id: TenantId,
        warehouse_id: Option<WarehouseId>,
        product_id: Option<ProductId>,
        scope: &StockScope,
        pagination: Pagination,
    ) -> Result<Page<StockMovement>, DomainError> {
        let mut count_query = QueryBuilder::<Postgres>::new(
            "SELECT COUNT(*) FROM stock_movements WHERE tenant_id = ",
        );
        count_query.push_bind(tenant_id.as_uuid());
        if let Some(warehouse_id) = warehouse_id {
            count_query
                .push(" AND warehouse_id = ")
                .push_bind(warehouse_id.as_uuid());
        }
        if let Some(product_id) = product_id {
            count_query
                .push(" AND product_id = ")
                .push_bind(product_id.as_uuid());
        }
        if !push_pg_scope(&mut count_query, scope, warehouse_id)? {
            return Ok(Page {
                items: Vec::new(),
                total: 0,
            });
        }
        let total: i64 = count_query
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;

        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT id, tenant_id, warehouse_id, product_id, movement_type, quantity, input_quantity, unit_id, unit_name_snapshot, unit_factor, balance_after, reference_type, reference_id, note, created_at FROM stock_movements WHERE tenant_id = ",
        );
        query.push_bind(tenant_id.as_uuid());
        if let Some(warehouse_id) = warehouse_id {
            query
                .push(" AND warehouse_id = ")
                .push_bind(warehouse_id.as_uuid());
        }
        if let Some(product_id) = product_id {
            query
                .push(" AND product_id = ")
                .push_bind(product_id.as_uuid());
        }
        push_pg_scope(&mut query, scope, warehouse_id)?;
        query
            .push(" ORDER BY created_at DESC, id DESC LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build_query_as::<StockMovementRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .into_iter()
            .map(|row| {
                Ok(StockMovement {
                    id: row.id.into(),
                    tenant_id: row.tenant_id.into(),
                    warehouse_id: row.warehouse_id.into(),
                    product_id: row.product_id.into(),
                    movement_type: parse_movement_type(&row.movement_type)?,
                    quantity: row.quantity,
                    input_quantity: row.input_quantity,
                    unit_id: row.unit_id.map(Into::into),
                    unit_name_snapshot: row.unit_name_snapshot,
                    unit_factor: row.unit_factor,
                    balance_after: row.balance_after,
                    reference_type: row.reference_type,
                    reference_id: row.reference_id,
                    note: row.note,
                    created_at: row.created_at,
                })
            })
            .collect::<Result<Vec<_>, crate::error::InfraError>>()
            .map_err(DomainError::from)?;
        Ok(Page { items, total })
    }
}
