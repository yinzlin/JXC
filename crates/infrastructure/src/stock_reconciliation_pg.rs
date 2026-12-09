#![cfg(feature = "postgres")]

use std::collections::BTreeSet;

use jxc_application::{
    AppError, ReconciliationCostFlow, ReconciliationFlow, ReconciliationStock,
    build_reconciliation_report,
};
use jxc_contracts::StockReconciliationReportDto;
use jxc_domain::{Money4, Qty4, TenantId, WarehouseId};
use sqlx::{PgPool, Postgres, QueryBuilder, Row};

use crate::error::InfraError;

pub(crate) async fn reconcile(
    pool: &PgPool,
    tenant_id: TenantId,
    warehouse_ids: &BTreeSet<WarehouseId>,
    warehouse_id: Option<WarehouseId>,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<StockReconciliationReportDto, AppError> {
    if warehouse_ids.is_empty() {
        return Err(AppError::Forbidden);
    }
    let mut stock_query = QueryBuilder::<Postgres>::new(
        "SELECT s.id,s.warehouse_id,s.sku_id,s.batch_no,s.qty,s.total_amount, \
                k.sku_code,g.name AS sku_name \
         FROM stocks s JOIN skus k ON k.tenant_id=s.tenant_id AND k.id=s.sku_id \
         JOIN goods g ON g.tenant_id=k.tenant_id AND g.id=k.goods_id \
         WHERE s.tenant_id=",
    );
    stock_query.push_bind(tenant_id.as_uuid());
    push_scope(
        &mut stock_query,
        "s.warehouse_id",
        warehouse_ids,
        warehouse_id,
    );
    stock_query.push(" ORDER BY s.warehouse_id,s.sku_id,s.batch_no,s.id");
    let stock_rows = stock_query
        .build()
        .fetch_all(pool)
        .await
        .map_err(InfraError::from)?;
    let stocks = stock_rows
        .iter()
        .map(|row| {
            Ok(ReconciliationStock {
                stock_id: row.try_get("id")?,
                warehouse_id: row.try_get("warehouse_id")?,
                sku_id: row.try_get("sku_id")?,
                sku_code: row.try_get("sku_code")?,
                sku_name: row.try_get("sku_name")?,
                batch_no: row.try_get("batch_no")?,
                quantity_raw: Qty4::from_decimal(row.try_get("qty")?)?.raw(),
                amount_raw: Money4::from_decimal(row.try_get("total_amount")?)?.raw(),
            })
        })
        .collect::<Result<Vec<_>, InfraError>>()
        .map_err(AppError::from)?;

    let mut flow_query = QueryBuilder::<Postgres>::new(
        "SELECT f.id,f.warehouse_id,f.sku_id,f.batch_no,f.direction,f.qty,f.qty_after, \
                f.occurred_at,f.reference_type,f.reference_id, \
                k.sku_code,g.name AS sku_name \
         FROM stock_flows f JOIN skus k ON k.tenant_id=f.tenant_id AND k.id=f.sku_id \
         JOIN goods g ON g.tenant_id=k.tenant_id AND g.id=k.goods_id \
         WHERE f.tenant_id=",
    );
    flow_query.push_bind(tenant_id.as_uuid());
    push_scope(
        &mut flow_query,
        "f.warehouse_id",
        warehouse_ids,
        warehouse_id,
    );
    flow_query.push(" ORDER BY f.warehouse_id,f.sku_id,f.batch_no,f.occurred_at,f.id");
    let flow_rows = flow_query
        .build()
        .fetch_all(pool)
        .await
        .map_err(InfraError::from)?;
    let flows = flow_rows
        .iter()
        .map(|row| {
            Ok(ReconciliationFlow {
                flow_id: row.try_get("id")?,
                warehouse_id: row.try_get("warehouse_id")?,
                sku_id: row.try_get("sku_id")?,
                sku_code: row.try_get("sku_code")?,
                sku_name: row.try_get("sku_name")?,
                batch_no: row.try_get("batch_no")?,
                direction: row.try_get("direction")?,
                quantity_raw: Qty4::from_decimal(row.try_get("qty")?)?.raw(),
                quantity_after_raw: Qty4::from_decimal(row.try_get("qty_after")?)?.raw(),
                occurred_at: row.try_get("occurred_at")?,
                reference_type: row.try_get("reference_type")?,
                reference_id: row.try_get("reference_id")?,
            })
        })
        .collect::<Result<Vec<_>, InfraError>>()
        .map_err(AppError::from)?;

    let mut cost_query = QueryBuilder::<Postgres>::new(
        "SELECT warehouse_id,sku_id,batch_no,direction,amount FROM stock_cost_flows \
         WHERE tenant_id=",
    );
    cost_query.push_bind(tenant_id.as_uuid());
    push_scope(&mut cost_query, "warehouse_id", warehouse_ids, warehouse_id);
    cost_query.push(" AND reversed=FALSE ORDER BY warehouse_id,sku_id,batch_no,occurred_at,id");
    let cost_rows = cost_query
        .build()
        .fetch_all(pool)
        .await
        .map_err(InfraError::from)?;
    let cost_flows = cost_rows
        .iter()
        .map(|row| {
            Ok(ReconciliationCostFlow {
                warehouse_id: row.try_get("warehouse_id")?,
                sku_id: row.try_get("sku_id")?,
                batch_no: row.try_get("batch_no")?,
                direction: row.try_get("direction")?,
                amount_raw: Money4::from_decimal(row.try_get("amount")?)?.raw(),
            })
        })
        .collect::<Result<Vec<_>, InfraError>>()
        .map_err(AppError::from)?;

    Ok(build_reconciliation_report(stocks, flows, cost_flows, now))
}

fn push_scope(
    query: &mut QueryBuilder<Postgres>,
    column: &str,
    ids: &BTreeSet<WarehouseId>,
    warehouse_id: Option<WarehouseId>,
) {
    query.push(format!(" AND {column} IN ("));
    let mut separated = query.separated(", ");
    for id in ids {
        separated.push_bind(id.as_uuid());
    }
    separated.push_unseparated(")");
    if let Some(id) = warehouse_id {
        query
            .push(format!(" AND {column}="))
            .push_bind(id.as_uuid());
    }
}
