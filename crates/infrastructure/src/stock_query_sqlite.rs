#![cfg(feature = "sqlite")]

use std::collections::BTreeSet;

use async_trait::async_trait;
use sqlx::{QueryBuilder, Row, Sqlite, SqlitePool};

use jxc_application::{AppError, StockLedgerQueryRepository};
use jxc_contracts::{
    CostLayerDto, ExpiredReleaseAuditDto, ExpiringStockV2Dto, StockBalanceV2Dto, StockFlowV2Dto,
    StockReconciliationReportDto,
};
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

    async fn list_cost_layers(
        &self,
        tenant_id: TenantId,
        warehouse_ids: Option<&BTreeSet<WarehouseId>>,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
        limit: i64,
    ) -> Result<Vec<CostLayerDto>, AppError> {
        let mut query = QueryBuilder::<Sqlite>::new(
            "SELECT id,warehouse_id,sku_id,batch_no,remaining_qty,unit_cost,remaining_amount,sequence \
               FROM ( \
                 SELECT l.id,l.warehouse_id,l.sku_id,l.batch_no,l.unit_cost,l.sequence, \
                        l.qty - COALESCE(SUM(CASE WHEN f.direction='out' AND f.reversed=0 \
                                             THEN f.qty ELSE 0 END),0) AS remaining_qty, \
                        l.amount - COALESCE(SUM(CASE WHEN f.direction='out' AND f.reversed=0 \
                                               THEN f.amount ELSE 0 END),0) AS remaining_amount \
                   FROM cost_layers l \
                   LEFT JOIN stock_cost_flows f \
                     ON f.tenant_id=l.tenant_id AND f.cost_layer_id=l.id \
                  WHERE l.tenant_id=",
        );
        query
            .push_bind(tenant_id.to_string())
            .push(" AND l.warehouse_id=")
            .push_bind(warehouse_id.to_string())
            .push(" AND l.sku_id=")
            .push_bind(sku_id.to_string());
        if let Some(ids) = warehouse_ids {
            query.push(" AND l.warehouse_id IN (");
            let mut separated = query.separated(", ");
            for id in ids {
                separated.push_bind(id.to_string());
            }
            separated.push_unseparated(")");
        }
        query
            .push(
                " AND EXISTS (SELECT 1 FROM stock_cost_flows r \
                                 WHERE r.tenant_id=l.tenant_id AND r.id=l.cost_flow_id \
                                   AND r.reversed=0) \
                    GROUP BY l.id ) \
                   WHERE remaining_qty > 0 ORDER BY sequence,id LIMIT ",
            )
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

    async fn reconcile_stocks(
        &self,
        tenant_id: TenantId,
        warehouse_ids: &BTreeSet<WarehouseId>,
        warehouse_id: Option<WarehouseId>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<StockReconciliationReportDto, AppError> {
        crate::stock_reconciliation_sqlite::reconcile(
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
            let mut query = QueryBuilder::<Sqlite>::new(select);
            query.push(
                " FROM audit_logs a JOIN stock_bills b \
                   ON b.tenant_id=a.tenant_id AND b.id=a.object_id \
                 LEFT JOIN users u ON u.tenant_id=a.tenant_id AND u.id=a.user_id \
                 WHERE a.tenant_id=",
            );
            query.push_bind(tenant_id.to_string());
            query.push(" AND a.action='stock.expired_release'");
            push_bill_read_scope(&mut query, warehouse_ids);
            if let Some(warehouse_id) = warehouse_id {
                query
                    .push(" AND (b.warehouse_id=")
                    .push_bind(warehouse_id.to_string())
                    .push(" OR b.target_warehouse_id=")
                    .push_bind(warehouse_id.to_string())
                    .push(" OR b.transit_warehouse_id=")
                    .push_bind(warehouse_id.to_string())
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

fn push_bill_read_scope(query: &mut QueryBuilder<Sqlite>, ids: &BTreeSet<WarehouseId>) {
    for column in [
        "b.warehouse_id",
        "b.target_warehouse_id",
        "b.transit_warehouse_id",
    ] {
        query.push(format!(" AND ({column} IS NULL OR {column} IN ("));
        let mut separated = query.separated(", ");
        for id in ids {
            separated.push_bind(id.to_string());
        }
        separated.push_unseparated("))");
    }
}

fn map_release_audit(row: &sqlx::sqlite::SqliteRow) -> Result<ExpiredReleaseAuditDto, InfraError> {
    let detail_text = support::text(row, "detail")?;
    let detail: serde_json::Value = serde_json::from_str(&detail_text)
        .map_err(|error| InfraError::message(format!("放行审计 detail 无效: {error}")))?;
    let bill_id = support::text(row, "object_id")?
        .parse::<uuid::Uuid>()
        .map_err(|error| InfraError::message(format!("审计单据 ID 无效: {error}")))?;
    let operator_user_id = row
        .try_get::<Option<String>, _>("user_id")?
        .map(|value| {
            value
                .parse::<uuid::Uuid>()
                .map_err(|error| InfraError::message(format!("审计用户 ID 无效: {error}")))
        })
        .transpose()?;
    let optional_uuid = |name: &str| -> Result<Option<uuid::Uuid>, InfraError> {
        row.try_get::<Option<String>, _>(name)?
            .map(|value| {
                value
                    .parse()
                    .map_err(|error| InfraError::message(format!("{name} 无效: {error}")))
            })
            .transpose()
    };
    Ok(ExpiredReleaseAuditDto {
        id: parse_uuid(row, "id")?,
        bill_id,
        bill_no: support::text(row, "bill_no")?,
        bill_type: support::text(row, "bill_type")?,
        stage: detail
            .get("stage")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string),
        reason: detail
            .get("reason")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string(),
        operator_user_id,
        operator_name: row.try_get("display_name")?,
        warehouse_id: optional_uuid("warehouse_id")?,
        target_warehouse_id: optional_uuid("target_warehouse_id")?,
        transit_warehouse_id: optional_uuid("transit_warehouse_id")?,
        created_at: support::datetime(row, "created_at")?,
    })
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

fn map_cost_layer(row: &sqlx::sqlite::SqliteRow) -> Result<CostLayerDto, InfraError> {
    Ok(CostLayerDto {
        id: parse_uuid(row, "id")?,
        warehouse_id: parse_uuid(row, "warehouse_id")?,
        sku_id: parse_uuid(row, "sku_id")?,
        batch_no: support::text(row, "batch_no")?,
        quantity: Qty4::from_raw(row.try_get("remaining_qty")?).to_string(),
        unit_cost: Price6::from_raw(row.try_get("unit_cost")?).to_string(),
        amount: Money4::from_raw(row.try_get("remaining_amount")?).to_string(),
        sequence: row.try_get("sequence")?,
    })
}

fn parse_uuid(row: &sqlx::sqlite::SqliteRow, name: &str) -> Result<uuid::Uuid, InfraError> {
    support::text(row, name)?
        .parse()
        .map_err(|error| InfraError::message(format!("无效 UUID {name}: {error}")))
}
