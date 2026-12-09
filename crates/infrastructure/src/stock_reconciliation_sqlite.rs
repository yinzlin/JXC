#![cfg(feature = "sqlite")]

use std::collections::BTreeSet;

use jxc_application::{
    AppError, ReconciliationCostFlow, ReconciliationFlow, ReconciliationStock,
    build_reconciliation_report,
};
use jxc_contracts::StockReconciliationReportDto;
use jxc_domain::{TenantId, WarehouseId};
use sqlx::{QueryBuilder, Row, Sqlite, SqlitePool};

use crate::{error::InfraError, sqlite::support};

pub(crate) async fn reconcile(
    pool: &SqlitePool,
    tenant_id: TenantId,
    warehouse_ids: &BTreeSet<WarehouseId>,
    warehouse_id: Option<WarehouseId>,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<StockReconciliationReportDto, AppError> {
    if warehouse_ids.is_empty() {
        return Err(AppError::Forbidden);
    }
    let mut stock_query = QueryBuilder::<Sqlite>::new(
        "SELECT s.id,s.warehouse_id,s.sku_id,s.batch_no,s.qty,s.total_amount, \
                k.sku_code,g.name AS sku_name \
         FROM stocks s JOIN skus k ON k.tenant_id=s.tenant_id AND k.id=s.sku_id \
         JOIN goods g ON g.tenant_id=k.tenant_id AND g.id=k.goods_id \
         WHERE s.tenant_id=",
    );
    stock_query.push_bind(tenant_id.to_string());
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
                stock_id: support::uuid(row, "id")?,
                warehouse_id: support::uuid(row, "warehouse_id")?,
                sku_id: support::uuid(row, "sku_id")?,
                sku_code: support::text(row, "sku_code")?,
                sku_name: support::text(row, "sku_name")?,
                batch_no: support::text(row, "batch_no")?,
                quantity_raw: row.try_get("qty")?,
                amount_raw: row.try_get("total_amount")?,
            })
        })
        .collect::<Result<Vec<_>, InfraError>>()
        .map_err(AppError::from)?;

    let mut flow_query = QueryBuilder::<Sqlite>::new(
        "SELECT f.id,f.warehouse_id,f.sku_id,f.batch_no,f.direction,f.qty,f.qty_after, \
                f.occurred_at,f.reference_type,f.reference_id, \
                k.sku_code,g.name AS sku_name \
         FROM stock_flows f JOIN skus k ON k.tenant_id=f.tenant_id AND k.id=f.sku_id \
         JOIN goods g ON g.tenant_id=k.tenant_id AND g.id=k.goods_id \
         WHERE f.tenant_id=",
    );
    flow_query.push_bind(tenant_id.to_string());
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
                flow_id: support::uuid(row, "id")?,
                warehouse_id: support::uuid(row, "warehouse_id")?,
                sku_id: support::uuid(row, "sku_id")?,
                sku_code: support::text(row, "sku_code")?,
                sku_name: support::text(row, "sku_name")?,
                batch_no: support::text(row, "batch_no")?,
                direction: support::text(row, "direction")?,
                quantity_raw: row.try_get("qty")?,
                quantity_after_raw: row.try_get("qty_after")?,
                occurred_at: support::datetime(row, "occurred_at")?,
                reference_type: support::text(row, "reference_type")?,
                reference_id: support::text(row, "reference_id")?,
            })
        })
        .collect::<Result<Vec<_>, InfraError>>()
        .map_err(AppError::from)?;

    let mut cost_query = QueryBuilder::<Sqlite>::new(
        "SELECT warehouse_id,sku_id,batch_no,direction,amount FROM stock_cost_flows \
         WHERE tenant_id=",
    );
    cost_query.push_bind(tenant_id.to_string());
    push_scope(&mut cost_query, "warehouse_id", warehouse_ids, warehouse_id);
    cost_query.push(" AND reversed=0 ORDER BY warehouse_id,sku_id,batch_no,occurred_at,id");
    let cost_rows = cost_query
        .build()
        .fetch_all(pool)
        .await
        .map_err(InfraError::from)?;
    let cost_flows = cost_rows
        .iter()
        .map(|row| {
            Ok(ReconciliationCostFlow {
                warehouse_id: support::uuid(row, "warehouse_id")?,
                sku_id: support::uuid(row, "sku_id")?,
                batch_no: support::text(row, "batch_no")?,
                direction: support::text(row, "direction")?,
                amount_raw: row.try_get("amount")?,
            })
        })
        .collect::<Result<Vec<_>, InfraError>>()
        .map_err(AppError::from)?;

    Ok(build_reconciliation_report(stocks, flows, cost_flows, now))
}

fn push_scope(
    query: &mut QueryBuilder<Sqlite>,
    column: &str,
    ids: &BTreeSet<WarehouseId>,
    warehouse_id: Option<WarehouseId>,
) {
    query.push(format!(" AND {column} IN ("));
    let mut separated = query.separated(", ");
    for id in ids {
        separated.push_bind(id.to_string());
    }
    separated.push_unseparated(")");
    if let Some(id) = warehouse_id {
        query
            .push(format!(" AND {column}="))
            .push_bind(id.to_string());
    }
}
