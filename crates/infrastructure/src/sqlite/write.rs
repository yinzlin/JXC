use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::{SqliteConnection, SqlitePool};
use uuid::Uuid;

use jxc_application::{
    AppError, InventoryWritePort, MasterDataWritePort, PurchaseOrderWritePort, SalesOrderWritePort,
};
use jxc_domain::*;

use crate::{
    error::InfraError,
    mapping::{parse_purchase_status, parse_sales_status},
    sqlite::support::{datetime, decimal, json, optional_text, text, timestamp, uuid},
};

pub struct SqliteMasterDataWriter {
    pool: SqlitePool,
}

impl SqliteMasterDataWriter {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl MasterDataWritePort for SqliteMasterDataWriter {
    async fn create_product(&self, product: &Product, key: &str) -> Result<Product, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            product.tenant_id,
            key,
            "product.create",
            "product",
            &product.sku,
        )
        .await?;
        if !inserted {
            let row = sqlx::query(
                "SELECT id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at FROM products WHERE tenant_id=?1 AND sku=?2",
            )
            .bind(product.tenant_id.to_string())
            .bind(&product.sku)
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::conflict("幂等键已用于其他商品创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_product(&row);
        }
        sqlx::query(
            "INSERT INTO products (id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        )
        .bind(product.id.to_string())
        .bind(product.tenant_id.to_string())
        .bind(&product.sku)
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(i64::from(product.active))
        .bind(serde_json::to_string(&product.metadata).map_err(InfraError::message)?)
        .bind(timestamp(product.created_at))
        .bind(timestamp(product.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(product.clone())
    }

    async fn update_product(&self, product: &Product, key: &str) -> Result<Product, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let reference = product.id.to_string();
        let inserted = reserve_idempotency(
            &mut tx,
            product.tenant_id,
            key,
            "product.update",
            "product",
            &reference,
        )
        .await?;
        if !inserted {
            let row = sqlx::query(
                "SELECT id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at FROM products WHERE tenant_id=?1 AND id=?2",
            )
            .bind(product.tenant_id.to_string())
            .bind(product.id.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::from(DomainError::not_found("商品不存在")))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_product(&row);
        }
        sqlx::query(
            "UPDATE products SET name=?3, specification=?4, unit=?5, active=?6, metadata=?7, updated_at=?8 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(product.tenant_id.to_string())
        .bind(product.id.to_string())
        .bind(&product.name)
        .bind(&product.specification)
        .bind(&product.unit)
        .bind(i64::from(product.active))
        .bind(serde_json::to_string(&product.metadata).map_err(InfraError::message)?)
        .bind(timestamp(product.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(product.clone())
    }

    async fn create_warehouse(
        &self,
        warehouse: &Warehouse,
        key: &str,
    ) -> Result<Warehouse, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let inserted = reserve_idempotency(
            &mut tx,
            warehouse.tenant_id,
            key,
            "warehouse.create",
            "warehouse",
            &warehouse.code,
        )
        .await?;
        if !inserted {
            let row = sqlx::query(
                "SELECT id, tenant_id, code, name, address, active, created_at, updated_at FROM warehouses WHERE tenant_id=?1 AND code=?2",
            )
            .bind(warehouse.tenant_id.to_string())
            .bind(&warehouse.code)
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::conflict("幂等键已用于其他仓库创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_warehouse(&row);
        }
        sqlx::query(
            "INSERT INTO warehouses (id, tenant_id, code, name, address, active, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        )
        .bind(warehouse.id.to_string())
        .bind(warehouse.tenant_id.to_string())
        .bind(&warehouse.code)
        .bind(&warehouse.name)
        .bind(&warehouse.address)
        .bind(i64::from(warehouse.active))
        .bind(timestamp(warehouse.created_at))
        .bind(timestamp(warehouse.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(warehouse.clone())
    }

    async fn update_warehouse(
        &self,
        warehouse: &Warehouse,
        key: &str,
    ) -> Result<Warehouse, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let reference = warehouse.id.to_string();
        let inserted = reserve_idempotency(
            &mut tx,
            warehouse.tenant_id,
            key,
            "warehouse.update",
            "warehouse",
            &reference,
        )
        .await?;
        if !inserted {
            let row = sqlx::query(
                "SELECT id, tenant_id, code, name, address, active, created_at, updated_at FROM warehouses WHERE tenant_id=?1 AND id=?2",
            )
            .bind(warehouse.tenant_id.to_string())
            .bind(warehouse.id.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::from(DomainError::not_found("仓库不存在")))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_warehouse(&row);
        }
        sqlx::query(
            "UPDATE warehouses SET name=?3, address=?4, active=?5, updated_at=?6 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(warehouse.tenant_id.to_string())
        .bind(warehouse.id.to_string())
        .bind(&warehouse.name)
        .bind(&warehouse.address)
        .bind(i64::from(warehouse.active))
        .bind(timestamp(warehouse.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(warehouse.clone())
    }

    async fn create_partner(&self, partner: &Partner, key: &str) -> Result<Partner, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let reference = format!("{}:{}", partner.kind.as_str(), partner.code);
        let inserted = reserve_idempotency(
            &mut tx,
            partner.tenant_id,
            key,
            "partner.create",
            "partner",
            &reference,
        )
        .await?;
        if !inserted {
            let row = sqlx::query(
                "SELECT id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at FROM partners WHERE tenant_id=?1 AND kind=?2 AND code=?3",
            )
            .bind(partner.tenant_id.to_string())
            .bind(partner.kind.as_str())
            .bind(&partner.code)
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::conflict("幂等键已用于其他往来单位创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_partner(&row);
        }
        sqlx::query(
            "INSERT INTO partners (id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        )
        .bind(partner.id.to_string())
        .bind(partner.tenant_id.to_string())
        .bind(partner.kind.as_str())
        .bind(&partner.code)
        .bind(&partner.name)
        .bind(&partner.contact_name)
        .bind(&partner.phone)
        .bind(i64::from(partner.active))
        .bind(timestamp(partner.created_at))
        .bind(timestamp(partner.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(partner.clone())
    }

    async fn update_partner(&self, partner: &Partner, key: &str) -> Result<Partner, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let reference = partner.id.to_string();
        let inserted = reserve_idempotency(
            &mut tx,
            partner.tenant_id,
            key,
            "partner.update",
            "partner",
            &reference,
        )
        .await?;
        if !inserted {
            let row = sqlx::query(
                "SELECT id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at FROM partners WHERE tenant_id=?1 AND id=?2",
            )
            .bind(partner.tenant_id.to_string())
            .bind(partner.id.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(InfraError::from)?
            .ok_or_else(|| AppError::from(DomainError::not_found("往来单位不存在")))?;
            tx.commit().await.map_err(InfraError::from)?;
            return map_partner(&row);
        }
        sqlx::query(
            "UPDATE partners SET name=?3, contact_name=?4, phone=?5, active=?6, updated_at=?7 WHERE tenant_id=?1 AND id=?2",
        )
        .bind(partner.tenant_id.to_string())
        .bind(partner.id.to_string())
        .bind(&partner.name)
        .bind(&partner.contact_name)
        .bind(&partner.phone)
        .bind(i64::from(partner.active))
        .bind(timestamp(partner.updated_at))
        .execute(&mut *tx)
        .await
        .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(partner.clone())
    }
}

pub struct SqlitePurchaseOrderWriter {
    pool: SqlitePool,
}

impl SqlitePurchaseOrderWriter {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PurchaseOrderWritePort for SqlitePurchaseOrderWriter {
    async fn create(
        &self,
        order: &PurchaseOrder,
        event: &DomainEvent,
        idempotency_key: &str,
    ) -> Result<(), AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        if !reserve_idempotency(
            &mut tx,
            order.tenant_id,
            idempotency_key,
            "purchase_order.create",
            "purchase_order",
            &order.id.to_string(),
        )
        .await?
        {
            return Err(AppError::conflict("幂等键已用于其他采购单创建请求"));
        }
        insert_purchase_order(&mut tx, order).await?;
        for line in &order.lines {
            sqlx::query(
                "INSERT INTO purchase_order_lines (id, tenant_id, order_id, product_id, quantity, received_quantity, unit_price) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            )
            .bind(line.id.to_string())
            .bind(order.tenant_id.to_string())
            .bind(order.id.to_string())
            .bind(line.product_id.to_string())
            .bind(line.quantity.to_string())
            .bind(line.received_quantity.to_string())
            .bind(line.unit_price.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        insert_outbox(&mut tx, event).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn update(
        &self,
        order: &PurchaseOrder,
        expected_status: PurchaseOrderStatus,
        idempotency_key: &str,
    ) -> Result<(), AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let current = load_purchase_order_row(&mut tx, order.tenant_id, order.id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("采购单不存在")))?;
        let operation = transition_operation(
            "purchase_order",
            expected_status.as_str(),
            order.status.as_str(),
        );
        if !reserve_idempotency(
            &mut tx,
            order.tenant_id,
            idempotency_key,
            &operation,
            "purchase_order",
            &order.id.to_string(),
        )
        .await?
        {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(());
        }
        if text(&current, "status")? != expected_status.as_str() {
            return Err(AppError::conflict("采购单状态已变化，请刷新后重试"));
        }
        update_purchase_order(&mut tx, order).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn receive(
        &self,
        tenant_id: TenantId,
        order_id: PurchaseOrderId,
        receipts: &[ReceiptLine],
        idempotency_key: &str,
    ) -> Result<PurchaseOrder, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let row = load_purchase_order_row(&mut tx, tenant_id, order_id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("采购单不存在")))?;
        if let Some((reference_type, reference)) = find_idempotency_reference(
            &mut tx,
            tenant_id,
            idempotency_key,
            "purchase_order.receive",
        )
        .await?
        {
            if reference_type != "purchase_order" || reference != order_id.to_string() {
                return Err(AppError::conflict("幂等键已被其他采购单操作使用"));
            }
            let order = load_purchase_order(&mut tx, tenant_id, order_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(order);
        }

        let mut order = map_purchase_order(&row)?;
        order.lines = load_purchase_lines(&mut tx, tenant_id, order_id).await?;
        let event = order.receive(receipts)?;
        update_purchase_order(&mut tx, &order).await?;
        for line in &order.lines {
            sqlx::query(
                "UPDATE purchase_order_lines SET received_quantity=?3 WHERE tenant_id=?1 AND id=?2",
            )
            .bind(tenant_id.to_string())
            .bind(line.id.to_string())
            .bind(line.received_quantity.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        if let DomainEvent::PurchaseReceived {
            warehouse_id,
            lines,
            ..
        } = &event
        {
            let mut lines = lines.clone();
            lines.sort_by_key(|line| line.product_id.as_uuid());
            for line in lines {
                apply_stock_delta(
                    &mut tx,
                    tenant_id,
                    *warehouse_id,
                    line.product_id,
                    parse_decimal(&line.quantity)?,
                    MovementType::PurchaseReceipt,
                    "purchase_order",
                    &order_id.to_string(),
                    None,
                )
                .await?;
            }
        }
        insert_outbox(&mut tx, &event).await?;
        reserve_idempotency(
            &mut tx,
            tenant_id,
            idempotency_key,
            "purchase_order.receive",
            "purchase_order",
            &order_id.to_string(),
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(order)
    }
}

pub struct SqliteSalesOrderWriter {
    pool: SqlitePool,
}

impl SqliteSalesOrderWriter {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl SalesOrderWritePort for SqliteSalesOrderWriter {
    async fn create(
        &self,
        order: &SalesOrder,
        event: &DomainEvent,
        idempotency_key: &str,
    ) -> Result<(), AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        if !reserve_idempotency(
            &mut tx,
            order.tenant_id,
            idempotency_key,
            "sales_order.create",
            "sales_order",
            &order.id.to_string(),
        )
        .await?
        {
            return Err(AppError::conflict("幂等键已用于其他销售单创建请求"));
        }
        insert_sales_order(&mut tx, order).await?;
        for line in &order.lines {
            sqlx::query(
                "INSERT INTO sales_order_lines (id, tenant_id, order_id, product_id, quantity, shipped_quantity, unit_price) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            )
            .bind(line.id.to_string())
            .bind(order.tenant_id.to_string())
            .bind(order.id.to_string())
            .bind(line.product_id.to_string())
            .bind(line.quantity.to_string())
            .bind(line.shipped_quantity.to_string())
            .bind(line.unit_price.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        insert_outbox(&mut tx, event).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn update(
        &self,
        order: &SalesOrder,
        expected_status: SalesOrderStatus,
        idempotency_key: &str,
    ) -> Result<(), AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let current = load_sales_order_row(&mut tx, order.tenant_id, order.id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("销售单不存在")))?;
        let operation = transition_operation(
            "sales_order",
            expected_status.as_str(),
            order.status.as_str(),
        );
        if !reserve_idempotency(
            &mut tx,
            order.tenant_id,
            idempotency_key,
            &operation,
            "sales_order",
            &order.id.to_string(),
        )
        .await?
        {
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(());
        }
        if text(&current, "status")? != expected_status.as_str() {
            return Err(AppError::conflict("销售单状态已变化，请刷新后重试"));
        }
        update_sales_order(&mut tx, order).await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(())
    }

    async fn ship(
        &self,
        tenant_id: TenantId,
        order_id: SalesOrderId,
        shipments: &[ShipmentLine],
        idempotency_key: &str,
    ) -> Result<SalesOrder, AppError> {
        let mut tx = begin_immediate(&self.pool).await?;
        let row = load_sales_order_row(&mut tx, tenant_id, order_id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("销售单不存在")))?;
        if let Some((reference_type, reference)) =
            find_idempotency_reference(&mut tx, tenant_id, idempotency_key, "sales_order.ship")
                .await?
        {
            if reference_type != "sales_order" || reference != order_id.to_string() {
                return Err(AppError::conflict("幂等键已被其他销售单操作使用"));
            }
            let order = load_sales_order(&mut tx, tenant_id, order_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(order);
        }

        let mut order = map_sales_order(&row)?;
        order.lines = load_sales_lines(&mut tx, tenant_id, order_id).await?;
        let event = order.ship(shipments)?;
        update_sales_order(&mut tx, &order).await?;
        for line in &order.lines {
            sqlx::query(
                "UPDATE sales_order_lines SET shipped_quantity=?3 WHERE tenant_id=?1 AND id=?2",
            )
            .bind(tenant_id.to_string())
            .bind(line.id.to_string())
            .bind(line.shipped_quantity.to_string())
            .execute(&mut *tx)
            .await
            .map_err(InfraError::from)?;
        }
        if let DomainEvent::SalesShipped {
            warehouse_id,
            lines,
            ..
        } = &event
        {
            let mut lines = lines.clone();
            lines.sort_by_key(|line| line.product_id.as_uuid());
            for line in lines {
                apply_stock_delta(
                    &mut tx,
                    tenant_id,
                    *warehouse_id,
                    line.product_id,
                    -parse_decimal(&line.quantity)?,
                    MovementType::SalesShipment,
                    "sales_order",
                    &order_id.to_string(),
                    None,
                )
                .await?;
            }
        }
        insert_outbox(&mut tx, &event).await?;
        reserve_idempotency(
            &mut tx,
            tenant_id,
            idempotency_key,
            "sales_order.ship",
            "sales_order",
            &order_id.to_string(),
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(order)
    }
}

pub struct SqliteInventoryWriter {
    pool: SqlitePool,
}

impl SqliteInventoryWriter {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl InventoryWritePort for SqliteInventoryWriter {
    async fn adjust(
        &self,
        tenant_id: TenantId,
        warehouse_id: WarehouseId,
        product_id: ProductId,
        quantity: Decimal,
        note: Option<String>,
        idempotency_key: &str,
    ) -> Result<StockBalance, AppError> {
        if quantity == Decimal::ZERO {
            return Err(AppError::from(DomainError::validation(
                "库存调整数量不能为 0",
            )));
        }
        let mut tx = begin_immediate(&self.pool).await?;
        if let Some((reference_type, reference)) =
            find_idempotency_reference(&mut tx, tenant_id, idempotency_key, "stock.adjust").await?
        {
            if reference_type != "stock_adjustment" || reference != idempotency_key {
                return Err(AppError::conflict("幂等键已被其他库存调整使用"));
            }
            let balance = load_stock_balance(&mut tx, tenant_id, warehouse_id, product_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(balance);
        }

        let product_active: bool =
            sqlx::query_scalar("SELECT active FROM products WHERE tenant_id=?1 AND id=?2")
                .bind(tenant_id.to_string())
                .bind(product_id.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
                .ok_or_else(|| AppError::from(DomainError::not_found("商品不存在")))?;
        if !product_active {
            return Err(AppError::conflict("商品已停用"));
        }
        let warehouse_active: bool =
            sqlx::query_scalar("SELECT active FROM warehouses WHERE tenant_id=?1 AND id=?2")
                .bind(tenant_id.to_string())
                .bind(warehouse_id.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
                .ok_or_else(|| AppError::from(DomainError::not_found("仓库不存在")))?;
        if !warehouse_active {
            return Err(AppError::conflict("仓库已停用"));
        }

        let movement_type = if quantity > Decimal::ZERO {
            MovementType::AdjustmentIn
        } else {
            MovementType::AdjustmentOut
        };
        let result = apply_stock_delta(
            &mut tx,
            tenant_id,
            warehouse_id,
            product_id,
            quantity,
            movement_type,
            "stock_adjustment",
            idempotency_key,
            note,
        )
        .await?;
        let event = DomainEvent::StockAdjusted {
            tenant_id,
            warehouse_id,
            product_id,
            quantity: quantity.to_string(),
            occurred_at: Utc::now(),
        };
        insert_outbox(&mut tx, &event).await?;
        reserve_idempotency(
            &mut tx,
            tenant_id,
            idempotency_key,
            "stock.adjust",
            "stock_adjustment",
            idempotency_key,
        )
        .await?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(StockBalance {
            tenant_id,
            warehouse_id,
            product_id,
            quantity: result.quantity,
            updated_at: result.updated_at,
        })
    }
}

async fn begin_immediate(
    pool: &SqlitePool,
) -> Result<sqlx::Transaction<'_, sqlx::Sqlite>, AppError> {
    pool.begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| AppError::infrastructure(error.to_string()))
}

#[allow(clippy::too_many_arguments)]
async fn apply_stock_delta(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    warehouse_id: WarehouseId,
    product_id: ProductId,
    delta: Decimal,
    movement_type: MovementType,
    reference_type: &str,
    reference_id: &str,
    note: Option<String>,
) -> Result<StockDeltaResult, AppError> {
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO stock_balances (tenant_id, warehouse_id, product_id, quantity, updated_at) VALUES (?1,?2,?3,'0',?4) ON CONFLICT DO NOTHING",
    )
    .bind(tenant_id.to_string())
    .bind(warehouse_id.to_string())
    .bind(product_id.to_string())
    .bind(timestamp(now))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;

    let current_row = sqlx::query(
        "SELECT quantity FROM stock_balances WHERE tenant_id=?1 AND warehouse_id=?2 AND product_id=?3",
    )
    .bind(tenant_id.to_string())
    .bind(warehouse_id.to_string())
    .bind(product_id.to_string())
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let current = decimal(&current_row, "quantity")?;
    let next = current + delta;
    if next < Decimal::ZERO {
        return Err(DomainError::InsufficientStock {
            available: current.to_string(),
            requested: delta.abs().to_string(),
        }
        .into());
    }
    let updated_at = Utc::now();
    sqlx::query(
        "UPDATE stock_balances SET quantity=?4, updated_at=?5 WHERE tenant_id=?1 AND warehouse_id=?2 AND product_id=?3",
    )
    .bind(tenant_id.to_string())
    .bind(warehouse_id.to_string())
    .bind(product_id.to_string())
    .bind(next.to_string())
    .bind(timestamp(updated_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let movement = StockMovement::new(
        tenant_id,
        warehouse_id,
        product_id,
        movement_type,
        delta.abs(),
        next,
        reference_type.to_string(),
        reference_id.to_string(),
        note,
    )?;
    sqlx::query(
        "INSERT INTO stock_movements (id, tenant_id, warehouse_id, product_id, movement_type, quantity, balance_after, reference_type, reference_id, note, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
    )
    .bind(movement.id.to_string())
    .bind(tenant_id.to_string())
    .bind(warehouse_id.to_string())
    .bind(product_id.to_string())
    .bind(movement.movement_type.as_str())
    .bind(movement.quantity.to_string())
    .bind(movement.balance_after.to_string())
    .bind(&movement.reference_type)
    .bind(&movement.reference_id)
    .bind(&movement.note)
    .bind(timestamp(movement.created_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(StockDeltaResult {
        quantity: next,
        updated_at,
    })
}

async fn load_stock_balance(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    warehouse_id: WarehouseId,
    product_id: ProductId,
) -> Result<StockBalance, AppError> {
    let row = sqlx::query(
        "SELECT quantity, updated_at FROM stock_balances WHERE tenant_id=?1 AND warehouse_id=?2 AND product_id=?3",
    )
    .bind(tenant_id.to_string())
    .bind(warehouse_id.to_string())
    .bind(product_id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    match row {
        Some(row) => Ok(StockBalance {
            tenant_id,
            warehouse_id,
            product_id,
            quantity: decimal(&row, "quantity")?,
            updated_at: datetime(&row, "updated_at")?,
        }),
        None => Ok(StockBalance {
            tenant_id,
            warehouse_id,
            product_id,
            quantity: Decimal::ZERO,
            updated_at: Utc::now(),
        }),
    }
}

async fn reserve_idempotency(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    key: &str,
    operation: &str,
    reference_type: &str,
    reference_id: &str,
) -> Result<bool, AppError> {
    let result = sqlx::query(
        "INSERT INTO idempotency_records (id, tenant_id, idempotency_key, operation, reference_type, reference_id) VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT DO NOTHING",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(tenant_id.to_string())
    .bind(key)
    .bind(operation)
    .bind(reference_type)
    .bind(reference_id)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if result.rows_affected() > 0 {
        return Ok(true);
    }
    let row = sqlx::query(
        "SELECT operation, reference_type, reference_id FROM idempotency_records WHERE tenant_id=?1 AND idempotency_key=?2",
    )
    .bind(tenant_id.to_string())
    .bind(key)
    .fetch_one(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    let existing = (
        text(&row, "operation")?,
        text(&row, "reference_type")?,
        text(&row, "reference_id")?,
    );
    if existing
        == (
            operation.to_string(),
            reference_type.to_string(),
            reference_id.to_string(),
        )
    {
        Ok(false)
    } else {
        Err(DomainError::conflict("幂等键已用于其他操作或对象").into())
    }
}

async fn find_idempotency_reference(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    key: &str,
    expected_operation: &str,
) -> Result<Option<(String, String)>, AppError> {
    let row = sqlx::query(
        "SELECT operation, reference_type, reference_id FROM idempotency_records WHERE tenant_id=?1 AND idempotency_key=?2",
    )
    .bind(tenant_id.to_string())
    .bind(key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    match row {
        Some(row) => {
            let operation = text(&row, "operation")?;
            if operation != expected_operation {
                return Err(DomainError::conflict("幂等键已被其他操作使用").into());
            }
            Ok(Some((
                text(&row, "reference_type")?,
                text(&row, "reference_id")?,
            )))
        }
        None => Ok(None),
    }
}

async fn insert_outbox(tx: &mut SqliteConnection, event: &DomainEvent) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO outbox_events (id, tenant_id, event_name, payload) VALUES (?1,?2,?3,?4)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(event.tenant_id().to_string())
    .bind(event.event_name())
    .bind(serde_json::to_string(event).map_err(InfraError::message)?)
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

async fn insert_purchase_order(
    tx: &mut SqliteConnection,
    order: &PurchaseOrder,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO purchase_orders (id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount, metadata, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
    )
    .bind(order.id.to_string())
    .bind(order.tenant_id.to_string())
    .bind(&order.order_no)
    .bind(order.supplier_id.to_string())
    .bind(order.warehouse_id.to_string())
    .bind(order.status.as_str())
    .bind(order.total_amount.to_string())
    .bind(serde_json::to_string(&order.metadata).map_err(InfraError::message)?)
    .bind(timestamp(order.created_at))
    .bind(timestamp(order.updated_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

async fn update_purchase_order(
    tx: &mut SqliteConnection,
    order: &PurchaseOrder,
) -> Result<(), AppError> {
    let result = sqlx::query(
        "UPDATE purchase_orders SET status=?3, total_amount=?4, metadata=?5, updated_at=?6 WHERE tenant_id=?1 AND id=?2",
    )
    .bind(order.tenant_id.to_string())
    .bind(order.id.to_string())
    .bind(order.status.as_str())
    .bind(order.total_amount.to_string())
    .bind(serde_json::to_string(&order.metadata).map_err(InfraError::message)?)
    .bind(timestamp(order.updated_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if result.rows_affected() == 0 {
        return Err(DomainError::not_found("采购单不存在").into());
    }
    Ok(())
}

async fn insert_sales_order(tx: &mut SqliteConnection, order: &SalesOrder) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO sales_orders (id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount, metadata, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
    )
    .bind(order.id.to_string())
    .bind(order.tenant_id.to_string())
    .bind(&order.order_no)
    .bind(order.customer_id.to_string())
    .bind(order.warehouse_id.to_string())
    .bind(order.status.as_str())
    .bind(order.total_amount.to_string())
    .bind(serde_json::to_string(&order.metadata).map_err(InfraError::message)?)
    .bind(timestamp(order.created_at))
    .bind(timestamp(order.updated_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    Ok(())
}

async fn update_sales_order(tx: &mut SqliteConnection, order: &SalesOrder) -> Result<(), AppError> {
    let result = sqlx::query(
        "UPDATE sales_orders SET status=?3, total_amount=?4, metadata=?5, updated_at=?6 WHERE tenant_id=?1 AND id=?2",
    )
    .bind(order.tenant_id.to_string())
    .bind(order.id.to_string())
    .bind(order.status.as_str())
    .bind(order.total_amount.to_string())
    .bind(serde_json::to_string(&order.metadata).map_err(InfraError::message)?)
    .bind(timestamp(order.updated_at))
    .execute(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    if result.rows_affected() == 0 {
        return Err(DomainError::not_found("销售单不存在").into());
    }
    Ok(())
}

async fn load_purchase_order_row(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    id: PurchaseOrderId,
) -> Result<Option<sqlx::sqlite::SqliteRow>, AppError> {
    sqlx::query(
        "SELECT id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount, metadata, created_at, updated_at FROM purchase_orders WHERE tenant_id=?1 AND id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| AppError::infrastructure(error.to_string()))
}

async fn load_sales_order_row(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    id: SalesOrderId,
) -> Result<Option<sqlx::sqlite::SqliteRow>, AppError> {
    sqlx::query(
        "SELECT id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount, metadata, created_at, updated_at FROM sales_orders WHERE tenant_id=?1 AND id=?2",
    )
    .bind(tenant_id.to_string())
    .bind(id.to_string())
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| AppError::infrastructure(error.to_string()))
}

async fn load_purchase_order(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    id: PurchaseOrderId,
) -> Result<PurchaseOrder, AppError> {
    let row = load_purchase_order_row(tx, tenant_id, id)
        .await?
        .ok_or_else(|| AppError::from(DomainError::not_found("采购单不存在")))?;
    let mut order = map_purchase_order(&row)?;
    order.lines = load_purchase_lines(tx, tenant_id, id).await?;
    Ok(order)
}

async fn load_sales_order(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    id: SalesOrderId,
) -> Result<SalesOrder, AppError> {
    let row = load_sales_order_row(tx, tenant_id, id)
        .await?
        .ok_or_else(|| AppError::from(DomainError::not_found("销售单不存在")))?;
    let mut order = map_sales_order(&row)?;
    order.lines = load_sales_lines(tx, tenant_id, id).await?;
    Ok(order)
}

async fn load_purchase_lines(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    order_id: PurchaseOrderId,
) -> Result<Vec<PurchaseOrderLine>, AppError> {
    let rows = sqlx::query(
        "SELECT id, product_id, quantity, received_quantity, unit_price FROM purchase_order_lines WHERE tenant_id=?1 AND order_id=?2 ORDER BY id",
    )
    .bind(tenant_id.to_string())
    .bind(order_id.to_string())
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    rows.iter().map(map_purchase_line).collect()
}

async fn load_sales_lines(
    tx: &mut SqliteConnection,
    tenant_id: TenantId,
    order_id: SalesOrderId,
) -> Result<Vec<SalesOrderLine>, AppError> {
    let rows = sqlx::query(
        "SELECT id, product_id, quantity, shipped_quantity, unit_price FROM sales_order_lines WHERE tenant_id=?1 AND order_id=?2 ORDER BY id",
    )
    .bind(tenant_id.to_string())
    .bind(order_id.to_string())
    .fetch_all(&mut *tx)
    .await
    .map_err(InfraError::from)?;
    rows.iter().map(map_sales_line).collect()
}

fn map_product(row: &sqlx::sqlite::SqliteRow) -> Result<Product, AppError> {
    Ok(Product {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        sku: text(row, "sku")?,
        name: text(row, "name")?,
        specification: optional_text(row, "specification")?,
        unit: text(row, "unit")?,
        active: super::support::boolean(row, "active")?,
        metadata: json(row, "metadata")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

fn map_warehouse(row: &sqlx::sqlite::SqliteRow) -> Result<Warehouse, AppError> {
    Ok(Warehouse {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        code: text(row, "code")?,
        name: text(row, "name")?,
        address: optional_text(row, "address")?,
        active: super::support::boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

fn map_partner(row: &sqlx::sqlite::SqliteRow) -> Result<Partner, AppError> {
    Ok(Partner {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        kind: crate::mapping::parse_partner_kind(&text(row, "kind")?)?,
        code: text(row, "code")?,
        name: text(row, "name")?,
        contact_name: optional_text(row, "contact_name")?,
        phone: optional_text(row, "phone")?,
        active: super::support::boolean(row, "active")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

fn map_purchase_line(row: &sqlx::sqlite::SqliteRow) -> Result<PurchaseOrderLine, AppError> {
    Ok(PurchaseOrderLine {
        id: uuid(row, "id")?.into(),
        product_id: uuid(row, "product_id")?.into(),
        quantity: decimal(row, "quantity")?,
        received_quantity: decimal(row, "received_quantity")?,
        unit_price: decimal(row, "unit_price")?,
    })
}

fn map_sales_line(row: &sqlx::sqlite::SqliteRow) -> Result<SalesOrderLine, AppError> {
    Ok(SalesOrderLine {
        id: uuid(row, "id")?.into(),
        product_id: uuid(row, "product_id")?.into(),
        quantity: decimal(row, "quantity")?,
        shipped_quantity: decimal(row, "shipped_quantity")?,
        unit_price: decimal(row, "unit_price")?,
    })
}

fn map_purchase_order(row: &sqlx::sqlite::SqliteRow) -> Result<PurchaseOrder, AppError> {
    Ok(PurchaseOrder {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        order_no: text(row, "order_no")?,
        supplier_id: uuid(row, "supplier_id")?.into(),
        warehouse_id: uuid(row, "warehouse_id")?.into(),
        status: parse_purchase_status(&text(row, "status")?)?,
        lines: Vec::new(),
        total_amount: decimal(row, "total_amount")?,
        metadata: json(row, "metadata")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

fn map_sales_order(row: &sqlx::sqlite::SqliteRow) -> Result<SalesOrder, AppError> {
    Ok(SalesOrder {
        id: uuid(row, "id")?.into(),
        tenant_id: uuid(row, "tenant_id")?.into(),
        order_no: text(row, "order_no")?,
        customer_id: uuid(row, "customer_id")?.into(),
        warehouse_id: uuid(row, "warehouse_id")?.into(),
        status: parse_sales_status(&text(row, "status")?)?,
        lines: Vec::new(),
        total_amount: decimal(row, "total_amount")?,
        metadata: json(row, "metadata")?,
        created_at: datetime(row, "created_at")?,
        updated_at: datetime(row, "updated_at")?,
    })
}

#[derive(Debug)]
struct StockDeltaResult {
    quantity: Decimal,
    updated_at: DateTime<Utc>,
}

fn transition_operation(aggregate: &str, expected: &str, actual: &str) -> String {
    format!("{aggregate}.{expected}_to_{actual}")
}

fn parse_decimal(value: &str) -> Result<Decimal, AppError> {
    value
        .parse::<Decimal>()
        .map_err(|error| AppError::infrastructure(format!("无效事件数量: {error}")))
}
