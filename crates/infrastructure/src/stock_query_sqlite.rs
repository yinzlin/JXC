#![cfg(feature = "sqlite")]

use std::collections::BTreeSet;

use async_trait::async_trait;
use sqlx::{QueryBuilder, Row, Sqlite, SqlitePool};

use jxc_application::{AppError, StockLedgerQueryRepository};
use jxc_contracts::{ExpiringStockV2Dto, StockBalanceV2Dto, StockFlowV2Dto};
use jxc_domain::*;

use crate::{error::InfraError, sqlite::support};

pub struct SqliteStockQueryRepository {
    pool: SqlitePool,
}

impl SqliteStockQueryRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl StockLedgerQueryRepository for SqliteStockQueryRepository {
    async fn list_balances(
        &self,
        tenant_id: TenantId,
        warehouse_ids: Option<&BTreeSet<WarehouseId>>,
        sku_id: Option<SkuId>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<StockBalanceV2Dto>, AppError> {
        let mut query = QueryBuilder::<Sqlite>::new(
            "SELECT id,warehouse_id,sku_id,batch_no,expire_date,qty,reserved_qty,avg_cost,total_amount,version FROM stocks WHERE tenant_id=",
        );
        query.push_bind(tenant_id.to_string());
        push_scope(&mut query, warehouse_ids);
        if let Some(sku_id) = sku_id {
            query.push(" AND sku_id=").push_bind(sku_id.to_string());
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
        let mut query = QueryBuilder::<Sqlite>::new(
            "SELECT id,warehouse_id,sku_id,batch_no,direction,movement_type,qty,qty_after,reference_type,reference_id,occurred_at FROM stock_flows WHERE tenant_id=",
        );
        query.push_bind(tenant_id.to_string());
        push_scope(&mut query, warehouse_ids);
        if let Some(sku_id) = sku_id {
            query.push(" AND sku_id=").push_bind(sku_id.to_string());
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
        let mut query = QueryBuilder::<Sqlite>::new(
            "SELECT id,warehouse_id,sku_id,batch_no,expire_date,qty,reserved_qty FROM stocks \
             WHERE tenant_id=",
        );
        query.push_bind(tenant_id.to_string());
        query
            .push(" AND expire_date IS NOT NULL AND qty>0 AND expire_date<=")
            .push_bind(cutoff.format("%Y-%m-%d").to_string());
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
                let quantity = Qty4::from_raw(row.try_get("qty").map_err(InfraError::from)?);
                let reserved =
                    Qty4::from_raw(row.try_get("reserved_qty").map_err(InfraError::from)?);
                let expire_date = support::optional_date(row, "expire_date")?
                    .ok_or_else(|| InfraError::message("效期行缺少 expire_date"))?;
                Ok(ExpiringStockV2Dto {
                    stock_id: parse_uuid(row, "id")?,
                    warehouse_id: parse_uuid(row, "warehouse_id")?,
                    sku_id: parse_uuid(row, "sku_id")?,
                    batch_no: support::text(row, "batch_no")?,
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

fn map_balance(row: &sqlx::sqlite::SqliteRow) -> Result<StockBalanceV2Dto, InfraError> {
    let quantity = Qty4::from_raw(row.try_get("qty")?);
    let reserved = Qty4::from_raw(row.try_get("reserved_qty")?);
    Ok(StockBalanceV2Dto {
        id: parse_uuid(row, "id")?,
        warehouse_id: parse_uuid(row, "warehouse_id")?,
        sku_id: parse_uuid(row, "sku_id")?,
        batch_no: support::text(row, "batch_no")?,
        expire_date: support::optional_date(row, "expire_date")?,
        quantity: quantity.to_string(),
        reserved_quantity: reserved.to_string(),
        available_quantity: quantity.checked_sub(reserved)?.to_string(),
        average_cost: Price6::from_raw(row.try_get("avg_cost")?).to_string(),
        total_amount: Money4::from_raw(row.try_get("total_amount")?).to_string(),
        version: row.try_get("version")?,
    })
}

fn map_flow(row: &sqlx::sqlite::SqliteRow) -> Result<StockFlowV2Dto, InfraError> {
    Ok(StockFlowV2Dto {
        id: parse_uuid(row, "id")?,
        warehouse_id: parse_uuid(row, "warehouse_id")?,
        sku_id: parse_uuid(row, "sku_id")?,
        batch_no: support::text(row, "batch_no")?,
        direction: support::text(row, "direction")?,
        movement_type: support::text(row, "movement_type")?,
        quantity: Qty4::from_raw(row.try_get("qty")?).to_string(),
        quantity_after: Qty4::from_raw(row.try_get("qty_after")?).to_string(),
        reference_type: support::text(row, "reference_type")?,
        reference_id: support::text(row, "reference_id")?,
        occurred_at: support::datetime(row, "occurred_at")?,
    })
}

fn push_scope(query: &mut QueryBuilder<Sqlite>, ids: Option<&BTreeSet<WarehouseId>>) {
    if let Some(ids) = ids {
        query.push(" AND warehouse_id IN (");
        let mut separated = query.separated(", ");
        for id in ids {
            separated.push_bind(id.to_string());
        }
        separated.push_unseparated(")");
    }
}

fn parse_uuid(row: &sqlx::sqlite::SqliteRow, name: &str) -> Result<uuid::Uuid, InfraError> {
    support::text(row, name)?
        .parse()
        .map_err(|error| InfraError::message(format!("无效 UUID {name}: {error}")))
}
