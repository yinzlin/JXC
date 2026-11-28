use std::{collections::HashMap, sync::Arc};

use async_trait::async_trait;
use chrono::Utc;
use serde_json::Value;
use sqlx::{QueryBuilder, Sqlite, SqlitePool};
use uuid::Uuid;

use jxc_domain::*;

use crate::{
    error::{InfraError, database_to_domain},
    mapping::{
        parse_movement_type, parse_partner_kind, parse_purchase_status, parse_role,
        parse_sales_status,
    },
    sqlite::support::{boolean, datetime, decimal, json, optional_text, text, uuid},
};

const PRODUCT_COLUMNS: &str =
    "id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at";
const WAREHOUSE_COLUMNS: &str =
    "id, tenant_id, code, name, address, active, created_at, updated_at";
const PARTNER_COLUMNS: &str =
    "id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at";

fn map_product(row: &sqlx::sqlite::SqliteRow) -> Result<Product, InfraError> {
    Ok(Product {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        sku: text(row, "sku")?,
        name: text(row, "name")?,
        specification: optional_text(row, "specification")?,
        unit: text(row, "unit")?,
        active: boolean(row, "active")?,
        metadata: json(row, "metadata")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

fn map_warehouse(row: &sqlx::sqlite::SqliteRow) -> Result<Warehouse, InfraError> {
    Ok(Warehouse {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        code: text(row, "code")?,
        name: text(row, "name")?,
        address: optional_text(row, "address")?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

fn map_partner(row: &sqlx::sqlite::SqliteRow) -> Result<Partner, InfraError> {
    Ok(Partner {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        kind: parse_partner_kind(&text(row, "kind")?)?,
        code: text(row, "code")?,
        name: text(row, "name")?,
        contact_name: optional_text(row, "contact_name")?,
        phone: optional_text(row, "phone")?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

fn map_user(row: &sqlx::sqlite::SqliteRow) -> Result<User, InfraError> {
    Ok(User {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        username: text(row, "username")?,
        password_hash: text(row, "password_hash")?,
        display_name: text(row, "display_name")?,
        role: parse_role(&text(row, "role")?)?,
        active: boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

fn map_purchase_line(row: &sqlx::sqlite::SqliteRow) -> Result<PurchaseOrderLine, InfraError> {
    Ok(PurchaseOrderLine {
        id: uuid(row, "id")?.into(),
        product_id: uuid(row, "product_id")?.into(),
        quantity: decimal(row, "quantity")?,
        received_quantity: decimal(row, "received_quantity")?,
        unit_price: decimal(row, "unit_price")?,
    })
}

fn map_sales_line(row: &sqlx::sqlite::SqliteRow) -> Result<SalesOrderLine, InfraError> {
    Ok(SalesOrderLine {
        id: uuid(row, "id")?.into(),
        product_id: uuid(row, "product_id")?.into(),
        quantity: decimal(row, "quantity")?,
        shipped_quantity: decimal(row, "shipped_quantity")?,
        unit_price: decimal(row, "unit_price")?,
    })
}

fn map_purchase_order(
    row: &sqlx::sqlite::SqliteRow,
    lines: Vec<PurchaseOrderLine>,
) -> Result<PurchaseOrder, InfraError> {
    Ok(PurchaseOrder {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        order_no: text(row, "order_no")?,
        supplier_id: uuid(row, "supplier_id")?.into(),
        warehouse_id: uuid(row, "warehouse_id")?.into(),
        status: parse_purchase_status(&text(row, "status")?)?,
        lines,
        total_amount: decimal(row, "total_amount")?,
        metadata: json(row, "metadata")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

fn map_sales_order(
    row: &sqlx::sqlite::SqliteRow,
    lines: Vec<SalesOrderLine>,
) -> Result<SalesOrder, InfraError> {
    Ok(SalesOrder {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        order_no: text(row, "order_no")?,
        customer_id: uuid(row, "customer_id")?.into(),
        warehouse_id: uuid(row, "warehouse_id")?.into(),
        status: parse_sales_status(&text(row, "status")?)?,
        lines,
        total_amount: decimal(row, "total_amount")?,
        metadata: json(row, "metadata")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

pub struct SqliteProductRepository {
    pool: SqlitePool,
}

impl SqliteProductRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ProductRepository for SqliteProductRepository {
    async fn create(&self, product: &Product) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO products
                (id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"#,
        )
        .bind(product.id.to_string())
        .bind(product.tenant_id.to_string())
        .bind(&product.sku)
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(i64::from(product.active))
        .bind(serde_json::to_string(&product.metadata).map_err(InfraError::message)?)
        .bind(product.created_at.to_rfc3339())
        .bind(product.updated_at.to_rfc3339())
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        Ok(())
    }

    async fn update(&self, product: &Product) -> Result<(), DomainError> {
        let result = sqlx::query(
            r#"UPDATE products SET name=?3, specification=?4, unit=?5, active=?6,
               metadata=?7, updated_at=?8 WHERE tenant_id=?1 AND id=?2"#,
        )
        .bind(product.tenant_id.to_string())
        .bind(product.id.to_string())
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(i64::from(product.active))
        .bind(serde_json::to_string(&product.metadata).map_err(InfraError::message)?)
        .bind(product.updated_at.to_rfc3339())
        .execute(&self.pool)
        .await
        .map_err(database_to_domain)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("商品不存在"));
        }
        Ok(())
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: ProductId,
    ) -> Result<Option<Product>, DomainError> {
        let row = sqlx::query(
            "SELECT id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at FROM products WHERE tenant_id=?1 AND id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(|row| map_product(&row).map_err(DomainError::from))
            .transpose()
    }

    async fn find_by_sku(
        &self,
        tenant_id: TenantId,
        sku: &str,
    ) -> Result<Option<Product>, DomainError> {
        let row = sqlx::query(
            "SELECT id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at FROM products WHERE tenant_id=?1 AND sku=?2",
        )
        .bind(tenant_id.to_string())
        .bind(sku)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(|row| map_product(&row).map_err(DomainError::from))
            .transpose()
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        keyword: Option<&str>,
        pagination: Pagination,
    ) -> Result<Page<Product>, DomainError> {
        let mut count =
            QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM products WHERE tenant_id = ");
        count.push_bind(tenant_id.to_string());
        if let Some(keyword) = keyword.filter(|value| !value.trim().is_empty()) {
            let pattern = format!("%{}%", keyword.trim());
            count
                .push(" AND (sku LIKE ")
                .push_bind(pattern.clone())
                .push(" COLLATE NOCASE OR name LIKE ")
                .push_bind(pattern)
                .push(" COLLATE NOCASE)");
        }
        let total = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;

        let mut query = QueryBuilder::<Sqlite>::new(format!(
            "SELECT {PRODUCT_COLUMNS} FROM products WHERE tenant_id = "
        ));
        query.push_bind(tenant_id.to_string());
        if let Some(keyword) = keyword.filter(|value| !value.trim().is_empty()) {
            let pattern = format!("%{}%", keyword.trim());
            query
                .push(" AND (sku LIKE ")
                .push_bind(pattern.clone())
                .push(" COLLATE NOCASE OR name LIKE ")
                .push_bind(pattern)
                .push(" COLLATE NOCASE)");
        }
        query
            .push(" ORDER BY created_at DESC, id DESC LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .iter()
            .map(map_product)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)?;
        Ok(Page { items, total })
    }
}

pub struct SqliteWarehouseRepository {
    pool: SqlitePool,
}

impl SqliteWarehouseRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl WarehouseRepository for SqliteWarehouseRepository {
    async fn create(&self, warehouse: &Warehouse) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO warehouses (id, tenant_id, code, name, address, active, created_at, updated_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8)"#,
        )
        .bind(warehouse.id.to_string()).bind(warehouse.tenant_id.to_string())
        .bind(&warehouse.code).bind(&warehouse.name).bind(&warehouse.address)
        .bind(i64::from(warehouse.active)).bind(warehouse.created_at.to_rfc3339()).bind(warehouse.updated_at.to_rfc3339())
        .execute(&self.pool).await.map_err(database_to_domain)?;
        Ok(())
    }

    async fn update(&self, warehouse: &Warehouse) -> Result<(), DomainError> {
        let result = sqlx::query(
            "UPDATE warehouses SET name=?3, address=?4, active=?5, updated_at=?6 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(warehouse.tenant_id.to_string()).bind(warehouse.id.to_string())
        .bind(&warehouse.name).bind(&warehouse.address).bind(i64::from(warehouse.active))
        .bind(warehouse.updated_at.to_rfc3339()).execute(&self.pool).await.map_err(database_to_domain)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("仓库不存在"));
        }
        Ok(())
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: WarehouseId,
    ) -> Result<Option<Warehouse>, DomainError> {
        let row = sqlx::query(
            "SELECT id, tenant_id, code, name, address, active, created_at, updated_at FROM warehouses WHERE tenant_id=?1 AND id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(|row| map_warehouse(&row).map_err(DomainError::from))
            .transpose()
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        keyword: Option<&str>,
        pagination: Pagination,
    ) -> Result<Page<Warehouse>, DomainError> {
        let mut count =
            QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM warehouses WHERE tenant_id = ");
        count.push_bind(tenant_id.to_string());
        if let Some(keyword) = keyword.filter(|value| !value.trim().is_empty()) {
            let pattern = format!("%{}%", keyword.trim());
            count
                .push(" AND (code LIKE ")
                .push_bind(pattern.clone())
                .push(" COLLATE NOCASE OR name LIKE ")
                .push_bind(pattern)
                .push(" COLLATE NOCASE)");
        }
        let total = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;

        let mut query = QueryBuilder::<Sqlite>::new(format!(
            "SELECT {WAREHOUSE_COLUMNS} FROM warehouses WHERE tenant_id = "
        ));
        query.push_bind(tenant_id.to_string());
        if let Some(keyword) = keyword.filter(|value| !value.trim().is_empty()) {
            let pattern = format!("%{}%", keyword.trim());
            query
                .push(" AND (code LIKE ")
                .push_bind(pattern.clone())
                .push(" COLLATE NOCASE OR name LIKE ")
                .push_bind(pattern)
                .push(" COLLATE NOCASE)");
        }
        query
            .push(" ORDER BY created_at DESC, id DESC LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .iter()
            .map(map_warehouse)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)?;
        Ok(Page { items, total })
    }
}

pub struct SqlitePartnerRepository {
    pool: SqlitePool,
}

impl SqlitePartnerRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PartnerRepository for SqlitePartnerRepository {
    async fn create(&self, partner: &Partner) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO partners
                (id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"#,
        )
        .bind(partner.id.to_string()).bind(partner.tenant_id.to_string()).bind(partner.kind.as_str())
        .bind(&partner.code).bind(&partner.name).bind(&partner.contact_name).bind(&partner.phone)
        .bind(i64::from(partner.active)).bind(partner.created_at.to_rfc3339()).bind(partner.updated_at.to_rfc3339())
        .execute(&self.pool).await.map_err(database_to_domain)?;
        Ok(())
    }

    async fn update(&self, partner: &Partner) -> Result<(), DomainError> {
        let result = sqlx::query(
            "UPDATE partners SET name=?3, contact_name=?4, phone=?5, active=?6, updated_at=?7 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(partner.tenant_id.to_string()).bind(partner.id.to_string()).bind(&partner.name)
        .bind(&partner.contact_name).bind(&partner.phone).bind(i64::from(partner.active))
        .bind(partner.updated_at.to_rfc3339()).execute(&self.pool).await.map_err(database_to_domain)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::not_found("往来单位不存在"));
        }
        Ok(())
    }

    async fn find(
        &self,
        tenant_id: TenantId,
        id: PartnerId,
    ) -> Result<Option<Partner>, DomainError> {
        let row = sqlx::query(
            "SELECT id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at FROM partners WHERE tenant_id=?1 AND id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(|row| map_partner(&row).map_err(DomainError::from))
            .transpose()
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        kind: Option<PartnerKind>,
        keyword: Option<&str>,
        pagination: Pagination,
    ) -> Result<Page<Partner>, DomainError> {
        let mut count =
            QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM partners WHERE tenant_id = ");
        count.push_bind(tenant_id.to_string());
        if let Some(kind) = kind {
            count.push(" AND kind = ").push_bind(kind.as_str());
        }
        if let Some(keyword) = keyword.filter(|value| !value.trim().is_empty()) {
            let pattern = format!("%{}%", keyword.trim());
            count
                .push(" AND (code LIKE ")
                .push_bind(pattern.clone())
                .push(" COLLATE NOCASE OR name LIKE ")
                .push_bind(pattern)
                .push(" COLLATE NOCASE)");
        }
        let total = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;

        let mut query = QueryBuilder::<Sqlite>::new(format!(
            "SELECT {PARTNER_COLUMNS} FROM partners WHERE tenant_id = "
        ));
        query.push_bind(tenant_id.to_string());
        if let Some(kind) = kind {
            query.push(" AND kind = ").push_bind(kind.as_str());
        }
        if let Some(keyword) = keyword.filter(|value| !value.trim().is_empty()) {
            let pattern = format!("%{}%", keyword.trim());
            query
                .push(" AND (code LIKE ")
                .push_bind(pattern.clone())
                .push(" COLLATE NOCASE OR name LIKE ")
                .push_bind(pattern)
                .push(" COLLATE NOCASE)");
        }
        query
            .push(" ORDER BY created_at DESC, id DESC LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .iter()
            .map(map_partner)
            .collect::<Result<Vec<_>, _>>()
            .map_err(DomainError::from)?;
        Ok(Page { items, total })
    }
}

pub struct SqlitePurchaseOrderRepository {
    pool: SqlitePool,
}

impl SqlitePurchaseOrderRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PurchaseOrderRepository for SqlitePurchaseOrderRepository {
    async fn create(&self, order: &PurchaseOrder) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO purchase_orders
                (id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount, metadata, created_at, updated_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"#,
        )
        .bind(order.id.to_string()).bind(order.tenant_id.to_string()).bind(&order.order_no)
        .bind(order.supplier_id.to_string()).bind(order.warehouse_id.to_string()).bind(order.status.as_str())
        .bind(order.total_amount.to_string()).bind(serde_json::to_string(&order.metadata).map_err(InfraError::message)?)
        .bind(order.created_at.to_rfc3339()).bind(order.updated_at.to_rfc3339())
        .execute(&self.pool).await.map_err(database_to_domain)?;
        Ok(())
    }

    async fn update(&self, order: &PurchaseOrder) -> Result<(), DomainError> {
        let result = sqlx::query(
            "UPDATE purchase_orders SET status=?3, total_amount=?4, metadata=?5, updated_at=?6 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(order.tenant_id.to_string()).bind(order.id.to_string()).bind(order.status.as_str())
        .bind(order.total_amount.to_string()).bind(serde_json::to_string(&order.metadata).map_err(InfraError::message)?)
        .bind(order.updated_at.to_rfc3339()).execute(&self.pool).await.map_err(database_to_domain)?;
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
        let row = sqlx::query(
            "SELECT id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount, metadata, created_at, updated_at FROM purchase_orders WHERE tenant_id=?1 AND id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        let Some(row) = row else { return Ok(None) };
        let mut lines = load_purchase_lines(&self.pool, tenant_id, &[row_id(&row, "id")?]).await?;
        let order =
            map_purchase_order(&row, lines.remove(&row_id(&row, "id")?).unwrap_or_default())?;
        Ok(Some(order))
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        pagination: Pagination,
    ) -> Result<Page<PurchaseOrder>, DomainError> {
        let total: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM purchase_orders WHERE tenant_id=?1")
                .bind(tenant_id.to_string())
                .fetch_one(&self.pool)
                .await
                .map_err(database_to_domain)?;
        let rows = sqlx::query(
            "SELECT id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount, metadata, created_at, updated_at FROM purchase_orders WHERE tenant_id=?1 ORDER BY created_at DESC, id DESC LIMIT ?2 OFFSET ?3",
        )
            .bind(tenant_id.to_string()).bind(pagination.limit).bind(pagination.offset)
            .fetch_all(&self.pool).await.map_err(database_to_domain)?;
        let ids = rows
            .iter()
            .map(|row| row_id(row, "id"))
            .collect::<Result<Vec<_>, _>>()?;
        let mut lines = load_purchase_lines(&self.pool, tenant_id, &ids).await?;
        let mut items = Vec::with_capacity(rows.len());
        for row in &rows {
            let id = row_id(row, "id")?;
            items.push(map_purchase_order(
                row,
                lines.remove(&id).unwrap_or_default(),
            )?);
        }
        Ok(Page { items, total })
    }
}

pub struct SqliteSalesOrderRepository {
    pool: SqlitePool,
}

impl SqliteSalesOrderRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl SalesOrderRepository for SqliteSalesOrderRepository {
    async fn create(&self, order: &SalesOrder) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO sales_orders
                (id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount, metadata, created_at, updated_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"#,
        )
        .bind(order.id.to_string()).bind(order.tenant_id.to_string()).bind(&order.order_no)
        .bind(order.customer_id.to_string()).bind(order.warehouse_id.to_string()).bind(order.status.as_str())
        .bind(order.total_amount.to_string()).bind(serde_json::to_string(&order.metadata).map_err(InfraError::message)?)
        .bind(order.created_at.to_rfc3339()).bind(order.updated_at.to_rfc3339())
        .execute(&self.pool).await.map_err(database_to_domain)?;
        Ok(())
    }

    async fn update(&self, order: &SalesOrder) -> Result<(), DomainError> {
        let result = sqlx::query(
            "UPDATE sales_orders SET status=?3, total_amount=?4, metadata=?5, updated_at=?6 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(order.tenant_id.to_string()).bind(order.id.to_string()).bind(order.status.as_str())
        .bind(order.total_amount.to_string()).bind(serde_json::to_string(&order.metadata).map_err(InfraError::message)?)
        .bind(order.updated_at.to_rfc3339()).execute(&self.pool).await.map_err(database_to_domain)?;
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
        let row = sqlx::query(
            "SELECT id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount, metadata, created_at, updated_at FROM sales_orders WHERE tenant_id=?1 AND id=?2",
        )
        .bind(tenant_id.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        let Some(row) = row else { return Ok(None) };
        let id = row_id(&row, "id")?;
        let mut lines = load_sales_lines(&self.pool, tenant_id, std::slice::from_ref(&id)).await?;
        let order = map_sales_order(&row, lines.remove(&id).unwrap_or_default())?;
        Ok(Some(order))
    }

    async fn list(
        &self,
        tenant_id: TenantId,
        pagination: Pagination,
    ) -> Result<Page<SalesOrder>, DomainError> {
        let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sales_orders WHERE tenant_id=?1")
            .bind(tenant_id.to_string())
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let rows = sqlx::query(
            "SELECT id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount, metadata, created_at, updated_at FROM sales_orders WHERE tenant_id=?1 ORDER BY created_at DESC, id DESC LIMIT ?2 OFFSET ?3",
        )
            .bind(tenant_id.to_string()).bind(pagination.limit).bind(pagination.offset)
            .fetch_all(&self.pool).await.map_err(database_to_domain)?;
        let ids = rows
            .iter()
            .map(|row| row_id(row, "id"))
            .collect::<Result<Vec<_>, _>>()?;
        let mut lines = load_sales_lines(&self.pool, tenant_id, &ids).await?;
        let mut items = Vec::with_capacity(rows.len());
        for row in &rows {
            let id = row_id(row, "id")?;
            items.push(map_sales_order(row, lines.remove(&id).unwrap_or_default())?);
        }
        Ok(Page { items, total })
    }
}

fn row_id(row: &sqlx::sqlite::SqliteRow, name: &str) -> Result<String, InfraError> {
    text(row, name)
}

async fn load_purchase_lines(
    pool: &SqlitePool,
    tenant_id: TenantId,
    order_ids: &[String],
) -> Result<HashMap<String, Vec<PurchaseOrderLine>>, DomainError> {
    let mut result = HashMap::new();
    if order_ids.is_empty() {
        return Ok(result);
    }
    let mut query = QueryBuilder::<Sqlite>::new(
        "SELECT id, order_id, product_id, quantity, received_quantity, unit_price FROM purchase_order_lines WHERE tenant_id = ",
    );
    query
        .push_bind(tenant_id.to_string())
        .push(" AND order_id IN (");
    let mut separated = query.separated(", ");
    for id in order_ids {
        separated.push_bind(id.clone());
    }
    query.push(") ORDER BY id");
    let rows = query
        .build()
        .fetch_all(pool)
        .await
        .map_err(database_to_domain)?;
    for row in rows {
        let order_id = text(&row, "order_id").map_err(DomainError::from)?;
        result
            .entry(order_id)
            .or_insert_with(Vec::new)
            .push(map_purchase_line(&row).map_err(DomainError::from)?);
    }
    Ok(result)
}

async fn load_sales_lines(
    pool: &SqlitePool,
    tenant_id: TenantId,
    order_ids: &[String],
) -> Result<HashMap<String, Vec<SalesOrderLine>>, DomainError> {
    let mut result = HashMap::new();
    if order_ids.is_empty() {
        return Ok(result);
    }
    let mut query = QueryBuilder::<Sqlite>::new(
        "SELECT id, order_id, product_id, quantity, shipped_quantity, unit_price FROM sales_order_lines WHERE tenant_id = ",
    );
    query
        .push_bind(tenant_id.to_string())
        .push(" AND order_id IN (");
    let mut separated = query.separated(", ");
    for id in order_ids {
        separated.push_bind(id.clone());
    }
    query.push(") ORDER BY id");
    let rows = query
        .build()
        .fetch_all(pool)
        .await
        .map_err(database_to_domain)?;
    for row in rows {
        let order_id = text(&row, "order_id").map_err(DomainError::from)?;
        result
            .entry(order_id)
            .or_insert_with(Vec::new)
            .push(map_sales_line(&row).map_err(DomainError::from)?);
    }
    Ok(result)
}

pub struct SqliteStockRepository {
    pool: SqlitePool,
}

impl SqliteStockRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl StockRepository for SqliteStockRepository {
    async fn list_balances(
        &self,
        tenant_id: TenantId,
        warehouse_id: Option<WarehouseId>,
        product_id: Option<ProductId>,
        pagination: Pagination,
    ) -> Result<Page<StockBalance>, DomainError> {
        let mut count =
            QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM stock_balances WHERE tenant_id = ");
        count.push_bind(tenant_id.to_string());
        if let Some(id) = warehouse_id {
            count.push(" AND warehouse_id = ").push_bind(id.to_string());
        }
        if let Some(id) = product_id {
            count.push(" AND product_id = ").push_bind(id.to_string());
        }
        let total = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;

        let mut query = QueryBuilder::<Sqlite>::new(
            "SELECT warehouse_id, product_id, quantity, updated_at FROM stock_balances WHERE tenant_id = ",
        );
        query.push_bind(tenant_id.to_string());
        if let Some(id) = warehouse_id {
            query.push(" AND warehouse_id = ").push_bind(id.to_string());
        }
        if let Some(id) = product_id {
            query.push(" AND product_id = ").push_bind(id.to_string());
        }
        query
            .push(" ORDER BY updated_at DESC, product_id DESC LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .iter()
            .map(|row| {
                Ok(StockBalance {
                    tenant_id,
                    warehouse_id: uuid(row, "warehouse_id")?.into(),
                    product_id: uuid(row, "product_id")?.into(),
                    quantity: decimal(row, "quantity")?,
                    updated_at: datetime(row, "updated_at")?,
                })
            })
            .collect::<Result<Vec<_>, InfraError>>()
            .map_err(DomainError::from)?;
        Ok(Page { items, total })
    }

    async fn list_movements(
        &self,
        tenant_id: TenantId,
        warehouse_id: Option<WarehouseId>,
        product_id: Option<ProductId>,
        pagination: Pagination,
    ) -> Result<Page<StockMovement>, DomainError> {
        let mut count =
            QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM stock_movements WHERE tenant_id = ");
        count.push_bind(tenant_id.to_string());
        if let Some(id) = warehouse_id {
            count.push(" AND warehouse_id = ").push_bind(id.to_string());
        }
        if let Some(id) = product_id {
            count.push(" AND product_id = ").push_bind(id.to_string());
        }
        let total = count
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)?;

        let mut query = QueryBuilder::<Sqlite>::new(
            "SELECT id, tenant_id, warehouse_id, product_id, movement_type, quantity, balance_after, reference_type, reference_id, note, created_at FROM stock_movements WHERE tenant_id = ",
        );
        query.push_bind(tenant_id.to_string());
        if let Some(id) = warehouse_id {
            query.push(" AND warehouse_id = ").push_bind(id.to_string());
        }
        if let Some(id) = product_id {
            query.push(" AND product_id = ").push_bind(id.to_string());
        }
        query
            .push(" ORDER BY created_at DESC, id DESC LIMIT ")
            .push_bind(pagination.limit)
            .push(" OFFSET ")
            .push_bind(pagination.offset);
        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(database_to_domain)?;
        let items = rows
            .iter()
            .map(|row| {
                Ok(StockMovement {
                    id: uuid(row, "id")?.into(),
                    tenant_id: uuid(row, "tenant_id")?.into(),
                    warehouse_id: uuid(row, "warehouse_id")?.into(),
                    product_id: uuid(row, "product_id")?.into(),
                    movement_type: parse_movement_type(&text(row, "movement_type")?)?,
                    quantity: decimal(row, "quantity")?,
                    balance_after: decimal(row, "balance_after")?,
                    reference_type: text(row, "reference_type")?,
                    reference_id: text(row, "reference_id")?,
                    note: optional_text(row, "note")?,
                    created_at: datetime(row, "created_at")?,
                })
            })
            .collect::<Result<Vec<_>, InfraError>>()
            .map_err(DomainError::from)?;
        Ok(Page { items, total })
    }
}

pub struct SqliteUserRepository {
    pool: SqlitePool,
}

impl SqliteUserRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl UserRepository for SqliteUserRepository {
    async fn create(&self, user: &User) -> Result<(), DomainError> {
        sqlx::query(
            r#"INSERT INTO users (id, tenant_id, username, password_hash, display_name, role, active, created_at, updated_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)"#,
        )
        .bind(user.id.to_string()).bind(user.tenant_id.to_string()).bind(&user.username).bind(&user.password_hash)
        .bind(&user.display_name).bind(user.role.as_str()).bind(i64::from(user.active))
        .bind(user.created_at.to_rfc3339()).bind(user.updated_at.to_rfc3339())
        .execute(&self.pool).await.map_err(database_to_domain)?;
        Ok(())
    }

    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, DomainError> {
        let row = sqlx::query(
            "SELECT id, tenant_id, username, password_hash, display_name, role, active, created_at, updated_at FROM users WHERE id=?1",
        )
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(database_to_domain)?;
        row.map(|row| map_user(&row).map_err(DomainError::from))
            .transpose()
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<User>, DomainError> {
        let row = sqlx::query(
            "SELECT id, tenant_id, username, password_hash, display_name, role, active, created_at, updated_at FROM users WHERE username=?1",
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await
        .map_err(database_to_domain)?;
        row.map(|row| map_user(&row).map_err(DomainError::from))
            .transpose()
    }

    async fn count(&self) -> Result<i64, DomainError> {
        sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&self.pool)
            .await
            .map_err(database_to_domain)
    }
}

pub struct SqliteSessionRepository {
    pool: SqlitePool,
}

impl SqliteSessionRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl SessionRepository for SqliteSessionRepository {
    async fn create(&self, session: &Session) -> Result<(), DomainError> {
        sqlx::query("INSERT INTO sessions (id, user_id, token_hash, expires_at, created_at) VALUES (?1,?2,?3,?4,?5)")
            .bind(session.id.to_string()).bind(session.user_id.to_string()).bind(&session.token_hash)
            .bind(session.expires_at.to_rfc3339()).bind(session.created_at.to_rfc3339())
            .execute(&self.pool).await.map_err(database_to_domain)?;
        Ok(())
    }

    async fn find_by_token_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<AuthenticatedUser>, DomainError> {
        let now = Utc::now().to_rfc3339();
        let row = sqlx::query(
            "SELECT u.id, u.tenant_id, u.username, u.password_hash, u.display_name, u.role, u.active, u.created_at, u.updated_at FROM users u JOIN sessions s ON s.user_id=u.id WHERE s.token_hash=?1 AND s.expires_at > ?2 AND u.active=1",
        )
        .bind(token_hash).bind(&now).fetch_optional(&self.pool).await.map_err(database_to_domain)?;
        let Some(row) = row else { return Ok(None) };
        let session_id: String =
            sqlx::query_scalar("SELECT id FROM sessions WHERE token_hash=?1 AND expires_at > ?2")
                .bind(token_hash)
                .bind(&now)
                .fetch_one(&self.pool)
                .await
                .map_err(database_to_domain)?;
        Ok(Some(AuthenticatedUser {
            user: map_user(&row).map_err(DomainError::from)?,
            session_id: Uuid::parse_str(&session_id)
                .map_err(|error| DomainError::conflict(error.to_string()))?
                .into(),
        }))
    }

    async fn delete(&self, id: SessionId) -> Result<(), DomainError> {
        sqlx::query("DELETE FROM sessions WHERE id=?1")
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(())
    }

    async fn delete_expired(&self) -> Result<u64, DomainError> {
        let result = sqlx::query("DELETE FROM sessions WHERE expires_at <= ?1")
            .bind(Utc::now().to_rfc3339())
            .execute(&self.pool)
            .await
            .map_err(database_to_domain)?;
        Ok(result.rows_affected())
    }
}

pub struct SqliteAuditLogRepository {
    pool: SqlitePool,
}

impl SqliteAuditLogRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl AuditLogRepository for SqliteAuditLogRepository {
    async fn append(
        &self,
        id: AuditLogId,
        tenant_id: Option<TenantId>,
        user_id: Option<UserId>,
        action: &str,
        object_type: &str,
        object_id: Option<&str>,
        detail: Value,
    ) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT INTO audit_logs (id, tenant_id, user_id, action, object_type, object_id, detail) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        )
        .bind(id.to_string()).bind(tenant_id.map(|value| value.to_string())).bind(user_id.map(|value| value.to_string()))
        .bind(action).bind(object_type).bind(object_id)
        .bind(serde_json::to_string(&detail).map_err(InfraError::message)?)
        .execute(&self.pool).await.map_err(database_to_domain)?;
        Ok(())
    }
}

pub struct SqliteRepositories {
    pool: SqlitePool,
    products: Arc<SqliteProductRepository>,
    warehouses: Arc<SqliteWarehouseRepository>,
    partners: Arc<SqlitePartnerRepository>,
    purchase_orders: Arc<SqlitePurchaseOrderRepository>,
    sales_orders: Arc<SqliteSalesOrderRepository>,
    stock: Arc<SqliteStockRepository>,
    users: Arc<SqliteUserRepository>,
    sessions: Arc<SqliteSessionRepository>,
    audit_logs: Arc<SqliteAuditLogRepository>,
}

impl SqliteRepositories {
    pub fn new(pool: SqlitePool) -> Self {
        Self {
            products: Arc::new(SqliteProductRepository::new(pool.clone())),
            warehouses: Arc::new(SqliteWarehouseRepository::new(pool.clone())),
            partners: Arc::new(SqlitePartnerRepository::new(pool.clone())),
            purchase_orders: Arc::new(SqlitePurchaseOrderRepository::new(pool.clone())),
            sales_orders: Arc::new(SqliteSalesOrderRepository::new(pool.clone())),
            stock: Arc::new(SqliteStockRepository::new(pool.clone())),
            users: Arc::new(SqliteUserRepository::new(pool.clone())),
            sessions: Arc::new(SqliteSessionRepository::new(pool.clone())),
            audit_logs: Arc::new(SqliteAuditLogRepository::new(pool.clone())),
            pool,
        }
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }
    pub fn product_repository(&self) -> Arc<dyn ProductRepository> {
        self.products.clone()
    }
    pub fn warehouse_repository(&self) -> Arc<dyn WarehouseRepository> {
        self.warehouses.clone()
    }
    pub fn partner_repository(&self) -> Arc<dyn PartnerRepository> {
        self.partners.clone()
    }
    pub fn purchase_order_repository(&self) -> Arc<dyn PurchaseOrderRepository> {
        self.purchase_orders.clone()
    }
    pub fn sales_order_repository(&self) -> Arc<dyn SalesOrderRepository> {
        self.sales_orders.clone()
    }
    pub fn stock_repository(&self) -> Arc<dyn StockRepository> {
        self.stock.clone()
    }
    pub fn user_repository(&self) -> Arc<dyn UserRepository> {
        self.users.clone()
    }
    pub fn session_repository(&self) -> Arc<dyn SessionRepository> {
        self.sessions.clone()
    }
    pub fn audit_log_repository(&self) -> Arc<dyn AuditLogRepository> {
        self.audit_logs.clone()
    }
}

impl jxc_application::RepositoryBundle for SqliteRepositories {
    fn products(&self) -> &dyn ProductRepository {
        self.products.as_ref()
    }
    fn warehouses(&self) -> &dyn WarehouseRepository {
        self.warehouses.as_ref()
    }
    fn partners(&self) -> &dyn PartnerRepository {
        self.partners.as_ref()
    }
    fn purchase_orders(&self) -> &dyn PurchaseOrderRepository {
        self.purchase_orders.as_ref()
    }
    fn sales_orders(&self) -> &dyn SalesOrderRepository {
        self.sales_orders.as_ref()
    }
    fn stock(&self) -> &dyn StockRepository {
        self.stock.as_ref()
    }
    fn users(&self) -> &dyn UserRepository {
        self.users.as_ref()
    }
    fn sessions(&self) -> &dyn SessionRepository {
        self.sessions.as_ref()
    }
    fn audit_logs(&self) -> &dyn AuditLogRepository {
        self.audit_logs.as_ref()
    }
}
