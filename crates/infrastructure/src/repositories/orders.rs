use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::FromRow;
use uuid::Uuid;

use jxc_domain::*;

use crate::{
    error::{InfraError, database_to_domain},
    mapping::{parse_purchase_status, parse_sales_status},
};

#[derive(Debug, FromRow)]
struct PurchaseOrderRow {
    id: Uuid,
    tenant_id: Uuid,
    order_no: String,
    supplier_id: Uuid,
    warehouse_id: Uuid,
    status: String,
    total_amount: Decimal,
    close_reason: Option<String>,
    closed_at: Option<DateTime<Utc>>,
    closed_by: Option<Uuid>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct PurchaseOrderLineRow {
    id: Uuid,
    order_id: Uuid,
    product_id: Uuid,
    quantity: Decimal,
    received_quantity: Decimal,
    unit_price: Decimal,
    unit_id: Option<Uuid>,
    unit_name_snapshot: String,
    unit_factor: Decimal,
    base_quantity: Decimal,
    received_base_quantity: Decimal,
    partner_product_name: Option<String>,
    partner_product_code: Option<String>,
}

#[derive(Debug, FromRow)]
struct SalesOrderRow {
    id: Uuid,
    tenant_id: Uuid,
    order_no: String,
    customer_id: Uuid,
    warehouse_id: Uuid,
    status: String,
    total_amount: Decimal,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct SalesOrderLineRow {
    id: Uuid,
    order_id: Uuid,
    product_id: Uuid,
    quantity: Decimal,
    shipped_quantity: Decimal,
    unit_price: Decimal,
    unit_id: Option<Uuid>,
    unit_name_snapshot: String,
    unit_factor: Decimal,
    base_quantity: Decimal,
    shipped_base_quantity: Decimal,
    partner_product_name: Option<String>,
    partner_product_code: Option<String>,
}

pub struct PgPurchaseOrderRepository {
    pool: sqlx::PgPool,
}

impl PgPurchaseOrderRepository {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PurchaseOrderRepository for PgPurchaseOrderRepository {
    async fn create(&self, order: &PurchaseOrder) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO purchase_orders
                (id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)"#,
        )
        .bind(order.id.as_uuid())
        .bind(order.tenant_id.as_uuid())
        .bind(&order.order_no)
        .bind(order.supplier_id.as_uuid())
        .bind(order.warehouse_id.as_uuid())
        .bind(order.status.as_str())
        .bind(order.total_amount)
        .bind(order.created_at)
        .bind(order.updated_at)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }

    async fn update(&self, order: &PurchaseOrder) -> Result<(), DomainError> {
        let result = sqlx::query(
            r#"UPDATE purchase_orders
               SET status=$3, total_amount=$4, updated_at=$5,
                   close_reason=$6, closed_at=$7, closed_by=$8
               WHERE tenant_id=$1 AND id=$2"#,
        )
        .bind(order.tenant_id.as_uuid())
        .bind(order.id.as_uuid())
        .bind(order.status.as_str())
        .bind(order.total_amount)
        .bind(order.updated_at)
        .bind(&order.close_reason)
        .bind(order.closed_at)
        .bind(order.closed_by.map(|id| id.as_uuid()))
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("采购单不存在"));
        }
        Ok(())
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: PurchaseOrderId,
    ) -> Result<Option<PurchaseOrder>, DomainError> {
        let row = sqlx::query_as::<_, PurchaseOrderRow>(
            r#"SELECT id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount,
                      close_reason, closed_at, closed_by, created_at, updated_at
               FROM purchase_orders WHERE tenant_id=$1 AND id=$2"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let mut lines = load_purchase_lines(&self.pool, tenant_id, &[row.id]).await?;
        let order_lines = lines.remove(&row.id).unwrap_or_default();
        Ok(Some(map_purchase_order(row, order_lines)?))
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        pagination: Pagination,
    ) -> Result<Page<PurchaseOrder>, DomainError> {
        let total: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM purchase_orders WHERE tenant_id=$1")
                .bind(tenant_id.as_uuid())
                .fetch_one(&self.pool)
                .await
                .map_err(database_to_domain)?;
        let rows = sqlx::query_as::<_, PurchaseOrderRow>(
            r#"SELECT id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount,
                      close_reason, closed_at, closed_by, created_at, updated_at
               FROM purchase_orders WHERE tenant_id=$1
               ORDER BY created_at DESC, id DESC LIMIT $2 OFFSET $3"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(pagination.limit)
        .bind(pagination.offset)
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;
        let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
        let mut lines = load_purchase_lines(&self.pool, tenant_id, &ids).await?;
        let items = rows
            .into_iter()
            .map(|row| {
                let order_lines = lines.remove(&row.id).unwrap_or_default();
                map_purchase_order(row, order_lines)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Page { items, total })
    }
}

pub struct PgSalesOrderRepository {
    pool: sqlx::PgPool,
}

impl PgSalesOrderRepository {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl SalesOrderRepository for PgSalesOrderRepository {
    async fn create(&self, order: &SalesOrder) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO sales_orders
                (id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)"#,
        )
        .bind(order.id.as_uuid())
        .bind(order.tenant_id.as_uuid())
        .bind(&order.order_no)
        .bind(order.customer_id.as_uuid())
        .bind(order.warehouse_id.as_uuid())
        .bind(order.status.as_str())
        .bind(order.total_amount)
        .bind(order.created_at)
        .bind(order.updated_at)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }

    async fn update(&self, order: &SalesOrder) -> Result<(), DomainError> {
        let result = sqlx::query(
            r#"UPDATE sales_orders SET status=$3, total_amount=$4, updated_at=$5
               WHERE tenant_id=$1 AND id=$2"#,
        )
        .bind(order.tenant_id.as_uuid())
        .bind(order.id.as_uuid())
        .bind(order.status.as_str())
        .bind(order.total_amount)
        .bind(order.updated_at)
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("销售单不存在"));
        }
        Ok(())
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: SalesOrderId,
    ) -> Result<Option<SalesOrder>, DomainError> {
        let row = sqlx::query_as::<_, SalesOrderRow>(
            r#"SELECT id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount, created_at, updated_at
               FROM sales_orders WHERE tenant_id=$1 AND id=$2"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let mut lines = load_sales_lines(&self.pool, tenant_id, &[row.id]).await?;
        let order_lines = lines.remove(&row.id).unwrap_or_default();
        Ok(Some(map_sales_order(row, order_lines)?))
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        pagination: Pagination,
    ) -> Result<Page<SalesOrder>, DomainError> {
        let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sales_orders WHERE tenant_id=$1")
            .bind(tenant_id.as_uuid())
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let rows = sqlx::query_as::<_, SalesOrderRow>(
            r#"SELECT id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount, created_at, updated_at
               FROM sales_orders WHERE tenant_id=$1
               ORDER BY created_at DESC, id DESC LIMIT $2 OFFSET $3"#,
        )
        .bind(tenant_id.as_uuid())
        .bind(pagination.limit)
        .bind(pagination.offset)
        .fetch_all(&self.pool)
        .await
        .map_err(database_to_domain)?;
        let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
        let mut lines = load_sales_lines(&self.pool, tenant_id, &ids).await?;
        let items = rows
            .into_iter()
            .map(|row| {
                let order_lines = lines.remove(&row.id).unwrap_or_default();
                map_sales_order(row, order_lines)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Page { items, total })
    }
}

async fn load_purchase_lines(
    pool: &sqlx::PgPool,
    tenant_id: TenantId,
    order_ids: &[Uuid],
) -> Result<std::collections::HashMap<Uuid, Vec<PurchaseOrderLine>>, DomainError> {
    let mut result = std::collections::HashMap::new();
    if order_ids.is_empty() {
        return Ok(result);
    }
    let rows = sqlx::query_as::<_, PurchaseOrderLineRow>(
        r#"SELECT id, order_id, product_id, quantity, received_quantity, unit_price, unit_id, unit_name_snapshot, unit_factor, base_quantity, received_base_quantity, partner_product_name, partner_product_code
           FROM purchase_order_lines WHERE tenant_id=$1 AND order_id = ANY($2)
           ORDER BY id"#,
    )
    .bind(tenant_id.as_uuid())
    .bind(order_ids)
    .fetch_all(pool)
    .await
    .map_err(database_to_domain)?;
    for row in rows {
        result
            .entry(row.order_id)
            .or_insert_with(Vec::new)
            .push(PurchaseOrderLine {
                id: row.id.into(),
                product_id: row.product_id.into(),
                quantity: row.quantity,
                received_quantity: row.received_quantity,
                unit_price: row.unit_price,
                unit_id: row.unit_id.map(Into::into),
                unit_name_snapshot: row.unit_name_snapshot,
                unit_factor: row.unit_factor,
                base_quantity: row.base_quantity,
                received_base_quantity: row.received_base_quantity,
                partner_product_name: row.partner_product_name,
                partner_product_code: row.partner_product_code,
            });
    }
    Ok(result)
}

async fn load_sales_lines(
    pool: &sqlx::PgPool,
    tenant_id: TenantId,
    order_ids: &[Uuid],
) -> Result<std::collections::HashMap<Uuid, Vec<SalesOrderLine>>, DomainError> {
    let mut result = std::collections::HashMap::new();
    if order_ids.is_empty() {
        return Ok(result);
    }
    let rows = sqlx::query_as::<_, SalesOrderLineRow>(
        r#"SELECT id, order_id, product_id, quantity, shipped_quantity, unit_price, unit_id, unit_name_snapshot, unit_factor, base_quantity, shipped_base_quantity, partner_product_name, partner_product_code
           FROM sales_order_lines WHERE tenant_id=$1 AND order_id = ANY($2)
           ORDER BY id"#,
    )
    .bind(tenant_id.as_uuid())
    .bind(order_ids)
    .fetch_all(pool)
    .await
    .map_err(database_to_domain)?;
    for row in rows {
        result
            .entry(row.order_id)
            .or_insert_with(Vec::new)
            .push(SalesOrderLine {
                id: row.id.into(),
                product_id: row.product_id.into(),
                quantity: row.quantity,
                shipped_quantity: row.shipped_quantity,
                unit_price: row.unit_price,
                unit_id: row.unit_id.map(Into::into),
                unit_name_snapshot: row.unit_name_snapshot,
                unit_factor: row.unit_factor,
                base_quantity: row.base_quantity,
                shipped_base_quantity: row.shipped_base_quantity,
                partner_product_name: row.partner_product_name,
                partner_product_code: row.partner_product_code,
            });
    }
    Ok(result)
}

fn map_purchase_order(
    row: PurchaseOrderRow,
    lines: Vec<PurchaseOrderLine>,
) -> Result<PurchaseOrder, InfraError> {
    Ok(PurchaseOrder {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        order_no: row.order_no,
        supplier_id: row.supplier_id.into(),
        warehouse_id: row.warehouse_id.into(),
        status: parse_purchase_status(&row.status)?,
        lines,
        total_amount: row.total_amount,
        close_reason: row.close_reason,
        closed_at: row.closed_at,
        closed_by: row.closed_by.map(Into::into),
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

fn map_sales_order(
    row: SalesOrderRow,
    lines: Vec<SalesOrderLine>,
) -> Result<SalesOrder, InfraError> {
    Ok(SalesOrder {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        order_no: row.order_no,
        customer_id: row.customer_id.into(),
        warehouse_id: row.warehouse_id.into(),
        status: parse_sales_status(&row.status)?,
        lines,
        total_amount: row.total_amount,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}
