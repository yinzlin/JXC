#![cfg(feature = "postgres")]

use std::collections::BTreeSet;

use async_trait::async_trait;
use sqlx::{PgPool, Postgres, QueryBuilder, Row};

use jxc_application::{AppError, StockLedgerQueryRepository};
use jxc_contracts::{
    CostLayerDto, ExpiredReleaseAuditDto, ExpiringStockV2Dto, StockBalanceV2Dto, StockFlowV2Dto,
    StockReconciliationReportDto,
};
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

    async fn list_cost_layers(
        &self,
        tenant_id: TenantId,
        warehouse_ids: Option<&BTreeSet<WarehouseId>>,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
        limit: i64,
    ) -> Result<Vec<CostLayerDto>, AppError> {
        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT id,warehouse_id,sku_id,batch_no,remaining_qty,unit_cost,remaining_amount,sequence \
               FROM ( \
                 SELECT l.id,l.warehouse_id,l.sku_id,l.batch_no,l.unit_cost,l.sequence, \
                        l.qty - COALESCE(SUM(CASE WHEN f.direction='out' AND f.reversed=FALSE \
                                             THEN f.qty ELSE 0 END),0) AS remaining_qty, \
                        l.amount - COALESCE(SUM(CASE WHEN f.direction='out' AND f.reversed=FALSE \
                                               THEN f.amount ELSE 0 END),0) AS remaining_amount \
                   FROM cost_layers l \
                   LEFT JOIN stock_cost_flows f \
                     ON f.tenant_id=l.tenant_id AND f.cost_layer_id=l.id \
                  WHERE l.tenant_id=",
        );
        query
            .push_bind(tenant_id.as_uuid())
            .push(" AND l.warehouse_id=")
            .push_bind(warehouse_id.as_uuid())
            .push(" AND l.sku_id=")
            .push_bind(sku_id.as_uuid());
        if let Some(ids) = warehouse_ids {
            query.push(" AND l.warehouse_id IN (");
            let mut separated = query.separated(", ");
            for id in ids {
                separated.push_bind(id.as_uuid());
            }
            separated.push_unseparated(")");
        }
        query
            .push(" AND EXISTS (SELECT 1 FROM stock_cost_flows r \
                                 WHERE r.tenant_id=l.tenant_id AND r.id=l.cost_flow_id \
                                   AND r.reversed=FALSE) \
                    GROUP BY l.id,l.warehouse_id,l.sku_id,l.batch_no,l.unit_cost,l.sequence,l.qty,l.amount ) t \
                   WHERE remaining_qty > 0 ORDER BY sequence,id LIMIT ")
            .push_bind(limit);
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        rows.iter()
            .map(map_cost_layer)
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

    async fn reconcile_stocks(
        &self,
        tenant_id: TenantId,
        warehouse_ids: &BTreeSet<WarehouseId>,
        warehouse_id: Option<WarehouseId>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<StockReconciliationReportDto, AppError> {
        crate::stock_reconciliation_pg::reconcile(
            &self.pool,
            tenant_id,
            warehouse_ids,
            warehouse_id,
            now,
        )
        .await
    }

    async fn list_expired_release_audits(
        &self,
        tenant_id: TenantId,
        warehouse_ids: &BTreeSet<WarehouseId>,
        warehouse_id: Option<WarehouseId>,
        limit: i64,
        offset: i64,
    ) -> Result<Page<ExpiredReleaseAuditDto>, AppError> {
        if warehouse_ids.is_empty() {
            return Ok(Page {
                items: Vec::new(),
                total: 0,
            });
        }
        let build_query = |select: &'static str| {
            let mut query = QueryBuilder::<Postgres>::new(select);
            query.push(
                " FROM audit_logs a JOIN stock_bills b \
                   ON b.tenant_id=a.tenant_id AND b.id::text=a.object_id \
                 LEFT JOIN users u ON u.tenant_id=a.tenant_id AND u.id=a.user_id \
                 WHERE a.tenant_id=",
            );
            query.push_bind(tenant_id.as_uuid());
            query.push(" AND a.action='stock.expired_release'");
            push_bill_read_scope(&mut query, warehouse_ids);
            if let Some(warehouse_id) = warehouse_id {
                query
                    .push(" AND (b.warehouse_id=")
                    .push_bind(warehouse_id.as_uuid())
                    .push(" OR b.target_warehouse_id=")
                    .push_bind(warehouse_id.as_uuid())
                    .push(" OR b.transit_warehouse_id=")
                    .push_bind(warehouse_id.as_uuid())
                    .push(")");
            }
            query
        };

        let total = build_query("SELECT COUNT(*)")
            .build_query_scalar::<i64>()
            .fetch_one(&self.pool)
            .await
            .map_err(InfraError::from)?;

        let mut query = build_query(
            "SELECT a.id,a.object_id,a.user_id,a.detail,a.created_at,u.display_name, \
                    b.bill_no,b.bill_type,b.warehouse_id,b.target_warehouse_id,b.transit_warehouse_id",
        );
        query
            .push(" ORDER BY a.created_at DESC,a.id DESC LIMIT ")
            .push_bind(limit)
            .push(" OFFSET ")
            .push_bind(offset);
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(InfraError::from)?;
        let items = rows
            .iter()
            .map(map_release_audit)
            .map(|result| result.map_err(AppError::from))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Page { items, total })
    }
}

fn push_bill_read_scope(query: &mut QueryBuilder<Postgres>, ids: &BTreeSet<WarehouseId>) {
    for column in [
        "b.warehouse_id",
        "b.target_warehouse_id",
        "b.transit_warehouse_id",
    ] {
        query.push(format!(" AND ({column} IS NULL OR {column} IN ("));
        let mut separated = query.separated(", ");
        for id in ids {
            separated.push_bind(id.as_uuid());
        }
        separated.push_unseparated("))");
    }
}

fn map_release_audit(row: &sqlx::postgres::PgRow) -> Result<ExpiredReleaseAuditDto, InfraError> {
    let detail: serde_json::Value = row.try_get("detail")?;
    let object_id: String = row.try_get("object_id")?;
    let bill_id = object_id
        .parse::<uuid::Uuid>()
        .map_err(|error| InfraError::message(format!("审计单据 ID 无效: {error}")))?;
    Ok(ExpiredReleaseAuditDto {
        id: row.try_get("id")?,
        bill_id,
        bill_no: row.try_get("bill_no")?,
        bill_type: row.try_get("bill_type")?,
        stage: detail
            .get("stage")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string),
        reason: detail
            .get("reason")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string(),
        operator_user_id: row.try_get("user_id")?,
        operator_name: row.try_get("display_name")?,
        warehouse_id: row.try_get("warehouse_id")?,
        target_warehouse_id: row.try_get("target_warehouse_id")?,
        transit_warehouse_id: row.try_get("transit_warehouse_id")?,
        created_at: row.try_get("created_at")?,
    })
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

fn map_cost_layer(row: &sqlx::postgres::PgRow) -> Result<CostLayerDto, InfraError> {
    Ok(CostLayerDto {
        id: row.try_get("id")?,
        warehouse_id: row.try_get("warehouse_id")?,
        sku_id: row.try_get("sku_id")?,
        batch_no: row.try_get("batch_no")?,
        quantity: qty(row, "remaining_qty")?.to_string(),
        unit_cost: Price6::from_decimal(row.try_get("unit_cost")?)?.to_string(),
        amount: Money4::from_decimal(row.try_get("remaining_amount")?)?.to_string(),
        sequence: row.try_get("sequence")?,
    })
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
        version: i64::from(row.try_get::<i32, _>("version")?),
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
