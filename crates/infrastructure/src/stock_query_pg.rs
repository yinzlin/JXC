#![cfg(feature = "postgres")]

use std::collections::BTreeSet;

use async_trait::async_trait;
use sqlx::{PgPool, Postgres, QueryBuilder, Row};

use jxc_application::{AppError, StockLedgerQueryRepository};
use jxc_contracts::{ExpiringStockV2Dto, StockBalanceV2Dto, StockFlowV2Dto};
use jxc_domain::*;

use crate::error::InfraError;

pub struct PgStockQueryRepository {
    pool: PgPool,
}

impl PgStockQueryRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl StockLedgerQueryRepository for PgStockQueryRepository {
    async fn list_balances(
        &self,
        tenant_id: TenantId,
        warehouse_ids: Option<&BTreeSet<WarehouseId>>,
        sku_id: Option<SkuId>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<StockBalanceV2Dto>, AppError> {
        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT id,warehouse_id,sku_id,batch_no,expire_date,qty,reserved_qty,avg_cost,total_amount,version FROM stocks WHERE tenant_id=",
        );
        query.push_bind(tenant_id.as_uuid());
        push_scope(&mut query, warehouse_ids);
        if let Some(sku_id) = sku_id {
            query.push(" AND sku_id=").push_bind(sku_id.as_uuid());
        }
        query
            .push(" ORDER BY warehouse_id,sku_id,batch_no LIMIT ")
            .push_bind(limit)
            .push(" OFFSET ")
            .push_bind(offset);
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        rows.iter()
            .map(map_balance)
            .map(|result| result.map_err(AppError::from))
            .collect()
    }

    async fn list_flows(
        &self,
        tenant_id: TenantId,
        warehouse_ids: Option<&BTreeSet<WarehouseId>>,
        sku_id: Option<SkuId>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<StockFlowV2Dto>, AppError> {
        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT id,warehouse_id,sku_id,batch_no,direction,movement_type,qty,qty_after,reference_type,reference_id,occurred_at FROM stock_flows WHERE tenant_id=",
        );
        query.push_bind(tenant_id.as_uuid());
        push_scope(&mut query, warehouse_ids);
        if let Some(sku_id) = sku_id {
            query.push(" AND sku_id=").push_bind(sku_id.as_uuid());
        }
        query
            .push(" ORDER BY occurred_at DESC,id DESC LIMIT ")
            .push_bind(limit)
            .push(" OFFSET ")
            .push_bind(offset);
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        rows.iter()
            .map(map_flow)
            .map(|result| result.map_err(AppError::from))
            .collect()
    }

    async fn list_expiring(
        &self,
        tenant_id: TenantId,
        warehouse_ids: Option<&BTreeSet<WarehouseId>>,
        days: i64,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<ExpiringStockV2Dto>, AppError> {
        let today = chrono::Utc::now().date_naive();
        let cutoff = today + chrono::Duration::days(days);
        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT id,warehouse_id,sku_id,batch_no,expire_date,qty,reserved_qty FROM stocks \
             WHERE tenant_id=",
        );
        query.push_bind(tenant_id.as_uuid());
        query
            .push(" AND expire_date IS NOT NULL AND qty>0 AND expire_date<=")
            .push_bind(cutoff);
        push_scope(&mut query, warehouse_ids);
        query
            .push(" ORDER BY expire_date,id LIMIT ")
            .push_bind(limit)
            .push(" OFFSET ")
            .push_bind(offset);
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        rows.iter()
            .map(|row| -> Result<ExpiringStockV2Dto, InfraError> {
                let quantity = qty(row, "qty")?;
                let reserved = qty(row, "reserved_qty")?;
                let expire_date: chrono::NaiveDate = row.try_get("expire_date")?;
                Ok(ExpiringStockV2Dto {
                    stock_id: row.try_get::<uuid::Uuid, _>("id")?,
                    warehouse_id: row.try_get::<uuid::Uuid, _>("warehouse_id")?,
                    sku_id: row.try_get::<uuid::Uuid, _>("sku_id")?,
                    batch_no: row.try_get("batch_no")?,
                    days_remaining: (expire_date - today).num_days(),
                    expire_date,
                    quantity: quantity.to_string(),
                    available_quantity: quantity.checked_sub(reserved)?.to_string(),
                })
            })
            .map(|result| result.map_err(AppError::from))
            .collect()
    }
}

fn push_scope(query: &mut QueryBuilder<Postgres>, ids: Option<&BTreeSet<WarehouseId>>) {
    if let Some(ids) = ids {
        query.push(" AND warehouse_id IN (");
        let mut separated = query.separated(", ");
        for id in ids {
            separated.push_bind(id.as_uuid());
        }
        separated.push_unseparated(")");
    }
}

fn qty(row: &sqlx::postgres::PgRow, name: &str) -> Result<Qty4, InfraError> {
    Ok(Qty4::from_decimal(row.try_get(name)?)?)
}
fn money(row: &sqlx::postgres::PgRow, name: &str) -> Result<Money4, InfraError> {
    Ok(Money4::from_decimal(row.try_get(name)?)?)
}
fn price(row: &sqlx::postgres::PgRow, name: &str) -> Result<Price6, InfraError> {
    Ok(Price6::from_decimal(row.try_get(name)?)?)
}

fn map_balance(row: &sqlx::postgres::PgRow) -> Result<StockBalanceV2Dto, InfraError> {
    let quantity = qty(row, "qty")?;
    let reserved = qty(row, "reserved_qty")?;
    Ok(StockBalanceV2Dto {
        id: row.try_get::<uuid::Uuid, _>("id")?,
        warehouse_id: row.try_get::<uuid::Uuid, _>("warehouse_id")?,
        sku_id: row.try_get::<uuid::Uuid, _>("sku_id")?,
        batch_no: row.try_get("batch_no")?,
        expire_date: row.try_get("expire_date")?,
        quantity: quantity.to_string(),
        reserved_quantity: reserved.to_string(),
        available_quantity: quantity.checked_sub(reserved)?.to_string(),
        average_cost: price(row, "avg_cost")?.to_string(),
        total_amount: money(row, "total_amount")?.to_string(),
        version: row.try_get("version")?,
    })
}

fn map_flow(row: &sqlx::postgres::PgRow) -> Result<StockFlowV2Dto, InfraError> {
    Ok(StockFlowV2Dto {
        id: row.try_get::<uuid::Uuid, _>("id")?,
        warehouse_id: row.try_get::<uuid::Uuid, _>("warehouse_id")?,
        sku_id: row.try_get::<uuid::Uuid, _>("sku_id")?,
        batch_no: row.try_get("batch_no")?,
        direction: row.try_get("direction")?,
        movement_type: row.try_get("movement_type")?,
        quantity: qty(row, "qty")?.to_string(),
        quantity_after: qty(row, "qty_after")?.to_string(),
        reference_type: row.try_get("reference_type")?,
        reference_id: row.try_get("reference_id")?,
        occurred_at: row.try_get("occurred_at")?,
    })
}
