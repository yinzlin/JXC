use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde_json::Value;
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

use jxc_application::{
    AppError, InventoryWritePort, MasterDataWritePort, PurchaseOrderWritePort, SalesOrderWritePort,
};
use jxc_domain::*;

use crate::{
    error::InfraError,
    mapping::{parse_purchase_status, parse_sales_status},
    repositories::master_data::{PartnerRow, ProductRow, WarehouseRow},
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
    metadata: Value,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct PurchaseOrderLineRow {
    id: Uuid,
    product_id: Uuid,
    quantity: Decimal,
    received_quantity: Decimal,
    unit_price: Decimal,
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
    metadata: Value,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct SalesOrderLineRow {
    id: Uuid,
    product_id: Uuid,
    quantity: Decimal,
    shipped_quantity: Decimal,
    unit_price: Decimal,
}

pub struct PgMasterDataWriter {
    pool: sqlx::PgPool,
}

impl PgMasterDataWriter {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl MasterDataWritePort for PgMasterDataWriter {
    async fn create_product(&self, product: &Product, key: &str) -> Result<Product, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
            let row = sqlx::query_as::<_, ProductRow>(
                "SELECT id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at FROM products WHERE tenant_id=$1 AND sku=$2",
            ).bind(product.tenant_id.as_uuid()).bind(&product.sku)
                .fetch_optional(&mut *tx).await.map_err(InfraError::from)?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他商品创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(row.into());
        }
        sqlx::query(
            "INSERT INTO products (id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
        ).bind(product.id.as_uuid()).bind(product.tenant_id.as_uuid())
            .bind(&product.sku).bind(&product.name).bind(&product.specification)
            .bind(&product.unit).bind(product.active).bind(&product.metadata)
            .bind(product.created_at).bind(product.updated_at)
            .execute(&mut *tx).await.map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(product.clone())
    }

    async fn update_product(&self, product: &Product, key: &str) -> Result<Product, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
            let row = sqlx::query_as::<_, ProductRow>(
                "SELECT id, tenant_id, sku, name, specification, unit, active, metadata, created_at, updated_at FROM products WHERE tenant_id=$1 AND id=$2",
            ).bind(product.tenant_id.as_uuid()).bind(product.id.as_uuid())
                .fetch_optional(&mut *tx).await.map_err(InfraError::from)?
                .ok_or_else(|| AppError::from(DomainError::not_found("商品不存在")))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(row.into());
        }
        sqlx::query(
            "UPDATE products SET name=$3, specification=$4, unit=$5, active=$6, metadata=$7, updated_at=$8 WHERE tenant_id=$1 AND id=$2",
        ).bind(product.tenant_id.as_uuid()).bind(product.id.as_uuid())
            .bind(&product.name).bind(&product.specification).bind(&product.unit)
            .bind(product.active).bind(&product.metadata).bind(product.updated_at)
            .execute(&mut *tx).await.map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(product.clone())
    }

    async fn create_warehouse(
        &self,
        warehouse: &Warehouse,
        key: &str,
    ) -> Result<Warehouse, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
            let row = sqlx::query_as::<_, WarehouseRow>(
                "SELECT id, tenant_id, code, name, address, active, created_at, updated_at FROM warehouses WHERE tenant_id=$1 AND code=$2",
            ).bind(warehouse.tenant_id.as_uuid()).bind(&warehouse.code)
                .fetch_optional(&mut *tx).await.map_err(InfraError::from)?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他仓库创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(row.into());
        }
        sqlx::query(
            "INSERT INTO warehouses (id, tenant_id, code, name, address, active, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
        ).bind(warehouse.id.as_uuid()).bind(warehouse.tenant_id.as_uuid())
            .bind(&warehouse.code).bind(&warehouse.name).bind(&warehouse.address)
            .bind(warehouse.active).bind(warehouse.created_at).bind(warehouse.updated_at)
            .execute(&mut *tx).await.map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(warehouse.clone())
    }

    async fn update_warehouse(
        &self,
        warehouse: &Warehouse,
        key: &str,
    ) -> Result<Warehouse, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
            let row = sqlx::query_as::<_, WarehouseRow>(
                "SELECT id, tenant_id, code, name, address, active, created_at, updated_at FROM warehouses WHERE tenant_id=$1 AND id=$2",
            ).bind(warehouse.tenant_id.as_uuid()).bind(warehouse.id.as_uuid())
                .fetch_optional(&mut *tx).await.map_err(InfraError::from)?
                .ok_or_else(|| AppError::from(DomainError::not_found("仓库不存在")))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(row.into());
        }
        sqlx::query(
            "UPDATE warehouses SET name=$3, address=$4, active=$5, updated_at=$6 WHERE tenant_id=$1 AND id=$2",
        ).bind(warehouse.tenant_id.as_uuid()).bind(warehouse.id.as_uuid())
            .bind(&warehouse.name).bind(&warehouse.address).bind(warehouse.active)
            .bind(warehouse.updated_at)
                            .execute(&mut *tx)
                            .await
                            .map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(warehouse.clone())
    }

    async fn create_partner(&self, partner: &Partner, key: &str) -> Result<Partner, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
            let row = sqlx::query_as::<_, PartnerRow>(
                "SELECT id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at FROM partners WHERE tenant_id=$1 AND kind=$2 AND code=$3",
            ).bind(partner.tenant_id.as_uuid()).bind(partner.kind.as_str()).bind(&partner.code)
                .fetch_optional(&mut *tx).await.map_err(InfraError::from)?
                .ok_or_else(|| AppError::conflict("幂等键已用于其他往来单位创建请求"))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(row.try_into().map_err(DomainError::from)?);
        }
        sqlx::query(
            "INSERT INTO partners (id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
        ).bind(partner.id.as_uuid()).bind(partner.tenant_id.as_uuid())
            .bind(partner.kind.as_str()).bind(&partner.code).bind(&partner.name)
            .bind(&partner.contact_name).bind(&partner.phone).bind(partner.active)
            .bind(partner.created_at).bind(partner.updated_at)
            .execute(&mut *tx).await.map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(partner.clone())
    }

    async fn update_partner(&self, partner: &Partner, key: &str) -> Result<Partner, AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
            let row = sqlx::query_as::<_, PartnerRow>(
                "SELECT id, tenant_id, kind, code, name, contact_name, phone, active, created_at, updated_at FROM partners WHERE tenant_id=$1 AND id=$2",
            ).bind(partner.tenant_id.as_uuid()).bind(partner.id.as_uuid())
                .fetch_optional(&mut *tx).await.map_err(InfraError::from)?
                .ok_or_else(|| AppError::from(DomainError::not_found("往来单位不存在")))?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(row.try_into().map_err(DomainError::from)?);
        }
        sqlx::query(
            "UPDATE partners SET name=$3, contact_name=$4, phone=$5, active=$6, updated_at=$7 WHERE tenant_id=$1 AND id=$2",
        ).bind(partner.tenant_id.as_uuid()).bind(partner.id.as_uuid())
            .bind(&partner.name).bind(&partner.contact_name).bind(&partner.phone)
            .bind(partner.active).bind(partner.updated_at)
            .execute(&mut *tx).await.map_err(InfraError::from)?;
        tx.commit().await.map_err(InfraError::from)?;
        Ok(partner.clone())
    }
}

pub struct PgPurchaseOrderWriter {
    pool: sqlx::PgPool,
}

impl PgPurchaseOrderWriter {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PurchaseOrderWritePort for PgPurchaseOrderWriter {
    async fn create(
        &self,
        order: &PurchaseOrder,
        event: &DomainEvent,
        idempotency_key: &str,
    ) -> Result<(), AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
                r#"INSERT INTO purchase_order_lines
                    (id, tenant_id, order_id, product_id, quantity, received_quantity, unit_price)
                   VALUES ($1,$2,$3,$4,$5,$6,$7)"#,
            )
            .bind(line.id.as_uuid())
            .bind(order.tenant_id.as_uuid())
            .bind(order.id.as_uuid())
            .bind(line.product_id.as_uuid())
            .bind(line.quantity)
            .bind(line.received_quantity)
            .bind(line.unit_price)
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let current = load_purchase_order_row(&mut tx, order.tenant_id, order.id, true)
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
            let reference =
                find_idempotency_reference(&mut tx, order.tenant_id, idempotency_key, &operation)
                    .await?
                    .ok_or_else(|| AppError::conflict("幂等键记录不完整"))?;
            if reference.0 != "purchase_order" || reference.1 != order.id.to_string() {
                return Err(AppError::conflict("幂等键已被其他采购单操作使用"));
            }
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(());
        }
        if current.status != expected_status.as_str() {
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let row = load_purchase_order_row(&mut tx, tenant_id, order_id, true)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("采购单不存在")))?;

        if let Some(reference) = find_idempotency_reference(
            &mut tx,
            tenant_id,
            idempotency_key,
            "purchase_order.receive",
        )
        .await?
        {
            if reference.0 != "purchase_order" || reference.1 != order_id.to_string() {
                return Err(AppError::conflict("幂等键已被其他采购单操作使用"));
            }
            let existing_id = PurchaseOrderId::from_uuid(parse_uuid(&reference.1)?);
            let order = load_purchase_order(&mut tx, tenant_id, existing_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(order);
        }

        let mut order = map_purchase_order(row)?;
        order.lines = load_purchase_lines(&mut tx, tenant_id, order_id).await?;
        let event = order.receive(receipts)?;
        update_purchase_order(&mut tx, &order).await?;
        for line in &order.lines {
            sqlx::query(
                "UPDATE purchase_order_lines SET received_quantity=$3 WHERE tenant_id=$1 AND id=$2",
            )
            .bind(tenant_id.as_uuid())
            .bind(line.id.as_uuid())
            .bind(line.received_quantity)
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
                let quantity = parse_decimal(&line.quantity)?;
                apply_stock_delta(
                    &mut tx,
                    tenant_id,
                    *warehouse_id,
                    line.product_id,
                    quantity,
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

pub struct PgSalesOrderWriter {
    pool: sqlx::PgPool,
}

impl PgSalesOrderWriter {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl SalesOrderWritePort for PgSalesOrderWriter {
    async fn create(
        &self,
        order: &SalesOrder,
        event: &DomainEvent,
        idempotency_key: &str,
    ) -> Result<(), AppError> {
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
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
                r#"INSERT INTO sales_order_lines
                    (id, tenant_id, order_id, product_id, quantity, shipped_quantity, unit_price)
                   VALUES ($1,$2,$3,$4,$5,$6,$7)"#,
            )
            .bind(line.id.as_uuid())
            .bind(order.tenant_id.as_uuid())
            .bind(order.id.as_uuid())
            .bind(line.product_id.as_uuid())
            .bind(line.quantity)
            .bind(line.shipped_quantity)
            .bind(line.unit_price)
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let current = load_sales_order_row(&mut tx, order.tenant_id, order.id, true)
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
            let reference =
                find_idempotency_reference(&mut tx, order.tenant_id, idempotency_key, &operation)
                    .await?
                    .ok_or_else(|| AppError::conflict("幂等键记录不完整"))?;
            if reference.0 != "sales_order" || reference.1 != order.id.to_string() {
                return Err(AppError::conflict("幂等键已被其他销售单操作使用"));
            }
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(());
        }
        if current.status != expected_status.as_str() {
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        let row = load_sales_order_row(&mut tx, tenant_id, order_id, true)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("销售单不存在")))?;

        if let Some(reference) =
            find_idempotency_reference(&mut tx, tenant_id, idempotency_key, "sales_order.ship")
                .await?
        {
            if reference.0 != "sales_order" || reference.1 != order_id.to_string() {
                return Err(AppError::conflict("幂等键已被其他销售单操作使用"));
            }
            let existing_id = SalesOrderId::from_uuid(parse_uuid(&reference.1)?);
            let order = load_sales_order(&mut tx, tenant_id, existing_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(order);
        }

        let mut order = map_sales_order(row)?;
        order.lines = load_sales_lines(&mut tx, tenant_id, order_id).await?;
        let event = order.ship(shipments)?;
        update_sales_order(&mut tx, &order).await?;
        for line in &order.lines {
            sqlx::query(
                "UPDATE sales_order_lines SET shipped_quantity=$3 WHERE tenant_id=$1 AND id=$2",
            )
            .bind(tenant_id.as_uuid())
            .bind(line.id.as_uuid())
            .bind(line.shipped_quantity)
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
                let quantity = parse_decimal(&line.quantity)?;
                apply_stock_delta(
                    &mut tx,
                    tenant_id,
                    *warehouse_id,
                    line.product_id,
                    -quantity,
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

pub struct PgInventoryWriter {
    pool: sqlx::PgPool,
}

impl PgInventoryWriter {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl InventoryWritePort for PgInventoryWriter {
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
        let mut tx = self.pool.begin().await.map_err(InfraError::from)?;
        if let Some(reference) =
            find_idempotency_reference(&mut tx, tenant_id, idempotency_key, "stock.adjust").await?
        {
            if reference.0 != "stock_adjustment" || reference.1 != idempotency_key {
                return Err(AppError::conflict("幂等键已被其他库存调整使用"));
            }
            let balance = load_stock_balance(&mut tx, tenant_id, warehouse_id, product_id).await?;
            tx.commit().await.map_err(InfraError::from)?;
            return Ok(balance);
        }

        let product_active: bool =
            sqlx::query_scalar("SELECT active FROM products WHERE tenant_id=$1 AND id=$2")
                .bind(tenant_id.as_uuid())
                .bind(product_id.as_uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(InfraError::from)?
                .ok_or_else(|| AppError::from(DomainError::not_found("商品不存在")))?;
        if !product_active {
            return Err(AppError::conflict("商品已停用"));
        }
        let warehouse_active: bool =
            sqlx::query_scalar("SELECT active FROM warehouses WHERE tenant_id=$1 AND id=$2")
                .bind(tenant_id.as_uuid())
                .bind(warehouse_id.as_uuid())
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

#[derive(Debug)]
struct StockDeltaResult {
    quantity: Decimal,
    updated_at: DateTime<Utc>,
}

/// 应用库存增量；参数覆盖锁键、引用与幂等元数据。
#[allow(clippy::too_many_arguments)]
async fn apply_stock_delta(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    warehouse_id: WarehouseId,
    product_id: ProductId,
    delta: Decimal,
    movement_type: MovementType,
    reference_type: &str,
    reference_id: &str,
    note: Option<String>,
) -> Result<StockDeltaResult, InfraError> {
    sqlx::query(
        r#"INSERT INTO stock_balances (tenant_id, warehouse_id, product_id, quantity, updated_at)
           VALUES ($1,$2,$3,0,NOW()) ON CONFLICT DO NOTHING"#,
    )
    .bind(tenant_id.as_uuid())
    .bind(warehouse_id.as_uuid())
    .bind(product_id.as_uuid())
    .execute(&mut *tx)
    .await?;

    let current: Decimal = sqlx::query_scalar(
        r#"SELECT quantity FROM stock_balances
           WHERE tenant_id=$1 AND warehouse_id=$2 AND product_id=$3 FOR UPDATE"#,
    )
    .bind(tenant_id.as_uuid())
    .bind(warehouse_id.as_uuid())
    .bind(product_id.as_uuid())
    .fetch_one(&mut *tx)
    .await?;
    let next = current + delta;
    if next < Decimal::ZERO {
        return Err(DomainError::InsufficientStock {
            available: current.to_string(),
            requested: delta.abs().to_string(),
        }
        .into());
    }
    let updated_at: DateTime<Utc> = sqlx::query_scalar(
        r#"UPDATE stock_balances SET quantity=$4, updated_at=NOW()
           WHERE tenant_id=$1 AND warehouse_id=$2 AND product_id=$3
           RETURNING updated_at"#,
    )
    .bind(tenant_id.as_uuid())
    .bind(warehouse_id.as_uuid())
    .bind(product_id.as_uuid())
    .bind(next)
    .fetch_one(&mut *tx)
    .await?;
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
        r#"INSERT INTO stock_movements
            (id, tenant_id, warehouse_id, product_id, movement_type, quantity, balance_after,
             reference_type, reference_id, note, created_at)
           VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)"#,
    )
    .bind(movement.id.as_uuid())
    .bind(tenant_id.as_uuid())
    .bind(warehouse_id.as_uuid())
    .bind(product_id.as_uuid())
    .bind(movement.movement_type.as_str())
    .bind(movement.quantity)
    .bind(movement.balance_after)
    .bind(&movement.reference_type)
    .bind(&movement.reference_id)
    .bind(&movement.note)
    .bind(movement.created_at)
    .execute(&mut *tx)
    .await?;
    Ok(StockDeltaResult {
        quantity: next,
        updated_at,
    })
}

async fn load_stock_balance(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    warehouse_id: WarehouseId,
    product_id: ProductId,
) -> Result<StockBalance, InfraError> {
    let row: Option<(Decimal, DateTime<Utc>)> = sqlx::query_as(
        r#"SELECT quantity, updated_at FROM stock_balances
           WHERE tenant_id=$1 AND warehouse_id=$2 AND product_id=$3"#,
    )
    .bind(tenant_id.as_uuid())
    .bind(warehouse_id.as_uuid())
    .bind(product_id.as_uuid())
    .fetch_optional(&mut *tx)
    .await?;
    let (quantity, updated_at) = row.unwrap_or((Decimal::ZERO, Utc::now()));
    Ok(StockBalance {
        tenant_id,
        warehouse_id,
        product_id,
        quantity,
        updated_at,
    })
}

fn transition_operation(aggregate: &str, expected: &str, actual: &str) -> String {
    format!("{aggregate}.{expected}_to_{actual}")
}

async fn reserve_idempotency(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    key: &str,
    operation: &str,
    reference_type: &str,
    reference_id: &str,
) -> Result<bool, InfraError> {
    let inserted = sqlx::query(
        r#"INSERT INTO idempotency_records
            (id, tenant_id, idempotency_key, operation, reference_type, reference_id)
           VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING RETURNING id"#,
    )
    .bind(Uuid::new_v4())
    .bind(tenant_id.as_uuid())
    .bind(key)
    .bind(operation)
    .bind(reference_type)
    .bind(reference_id)
    .fetch_optional(&mut *tx)
    .await?
    .is_some();
    if inserted {
        return Ok(true);
    }
    let existing: (String, String, String) = sqlx::query_as(
        "SELECT operation, reference_type, reference_id FROM idempotency_records WHERE tenant_id=$1 AND idempotency_key=$2",
    )
    .bind(tenant_id.as_uuid())
    .bind(key)
    .fetch_one(&mut *tx)
    .await?;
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
    tx: &mut PgConnection,
    tenant_id: TenantId,
    key: &str,
    expected_operation: &str,
) -> Result<Option<(String, String)>, InfraError> {
    let row: Option<(String, String, String)> = sqlx::query_as(
        r#"SELECT operation, reference_type, reference_id FROM idempotency_records
           WHERE tenant_id=$1 AND idempotency_key=$2"#,
    )
    .bind(tenant_id.as_uuid())
    .bind(key)
    .fetch_optional(&mut *tx)
    .await?;
    match row {
        Some((operation, reference_type, reference_id)) => {
            if operation != expected_operation {
                return Err(DomainError::conflict("幂等键已被其他操作使用").into());
            }
            Ok(Some((reference_type, reference_id)))
        }
        None => Ok(None),
    }
}

async fn insert_outbox(tx: &mut PgConnection, event: &DomainEvent) -> Result<(), InfraError> {
    sqlx::query(
        r#"INSERT INTO outbox_events (id, tenant_id, event_name, payload)
           VALUES ($1,$2,$3,$4)"#,
    )
    .bind(Uuid::new_v4())
    .bind(event.tenant_id().as_uuid())
    .bind(event.event_name())
    .bind(serde_json::to_value(event).map_err(|error| InfraError::message(error.to_string()))?)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn insert_purchase_order(
    tx: &mut PgConnection,
    order: &PurchaseOrder,
) -> Result<(), InfraError> {
    sqlx::query(
        r#"INSERT INTO purchase_orders
            (id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount, metadata, created_at, updated_at)
           VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)"#,
    )
    .bind(order.id.as_uuid())
    .bind(order.tenant_id.as_uuid())
    .bind(&order.order_no)
    .bind(order.supplier_id.as_uuid())
    .bind(order.warehouse_id.as_uuid())
    .bind(order.status.as_str())
    .bind(order.total_amount)
    .bind(&order.metadata)
    .bind(order.created_at)
    .bind(order.updated_at)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn update_purchase_order(
    tx: &mut PgConnection,
    order: &PurchaseOrder,
) -> Result<(), InfraError> {
    let result = sqlx::query(
        r#"UPDATE purchase_orders SET status=$3, total_amount=$4, metadata=$5, updated_at=$6
           WHERE tenant_id=$1 AND id=$2"#,
    )
    .bind(order.tenant_id.as_uuid())
    .bind(order.id.as_uuid())
    .bind(order.status.as_str())
    .bind(order.total_amount)
    .bind(&order.metadata)
    .bind(order.updated_at)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() == 0 {
        return Err(DomainError::not_found("采购单不存在").into());
    }
    Ok(())
}

async fn insert_sales_order(tx: &mut PgConnection, order: &SalesOrder) -> Result<(), InfraError> {
    sqlx::query(
        r#"INSERT INTO sales_orders
            (id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount, metadata, created_at, updated_at)
           VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)"#,
    )
    .bind(order.id.as_uuid())
    .bind(order.tenant_id.as_uuid())
    .bind(&order.order_no)
    .bind(order.customer_id.as_uuid())
    .bind(order.warehouse_id.as_uuid())
    .bind(order.status.as_str())
    .bind(order.total_amount)
    .bind(&order.metadata)
    .bind(order.created_at)
    .bind(order.updated_at)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn update_sales_order(tx: &mut PgConnection, order: &SalesOrder) -> Result<(), InfraError> {
    let result = sqlx::query(
        r#"UPDATE sales_orders SET status=$3, total_amount=$4, metadata=$5, updated_at=$6
           WHERE tenant_id=$1 AND id=$2"#,
    )
    .bind(order.tenant_id.as_uuid())
    .bind(order.id.as_uuid())
    .bind(order.status.as_str())
    .bind(order.total_amount)
    .bind(&order.metadata)
    .bind(order.updated_at)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() == 0 {
        return Err(DomainError::not_found("销售单不存在").into());
    }
    Ok(())
}

async fn load_purchase_order_row(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    id: PurchaseOrderId,
    lock: bool,
) -> Result<Option<PurchaseOrderRow>, InfraError> {
    let sql = if lock {
        r#"SELECT id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount, metadata, created_at, updated_at
           FROM purchase_orders WHERE tenant_id=$1 AND id=$2 FOR UPDATE"#
    } else {
        r#"SELECT id, tenant_id, order_no, supplier_id, warehouse_id, status, total_amount, metadata, created_at, updated_at
           FROM purchase_orders WHERE tenant_id=$1 AND id=$2"#
    };
    sqlx::query_as::<_, PurchaseOrderRow>(sql)
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)
}

async fn load_sales_order_row(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    id: SalesOrderId,
    lock: bool,
) -> Result<Option<SalesOrderRow>, InfraError> {
    let sql = if lock {
        r#"SELECT id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount, metadata, created_at, updated_at
           FROM sales_orders WHERE tenant_id=$1 AND id=$2 FOR UPDATE"#
    } else {
        r#"SELECT id, tenant_id, order_no, customer_id, warehouse_id, status, total_amount, metadata, created_at, updated_at
           FROM sales_orders WHERE tenant_id=$1 AND id=$2"#
    };
    sqlx::query_as::<_, SalesOrderRow>(sql)
        .bind(tenant_id.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(InfraError::from)
}

async fn load_purchase_order(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    id: PurchaseOrderId,
) -> Result<PurchaseOrder, InfraError> {
    let row = load_purchase_order_row(tx, tenant_id, id, false)
        .await?
        .ok_or_else(|| DomainError::not_found("采购单不存在"))?;
    let mut order = map_purchase_order(row)?;
    order.lines = load_purchase_lines(tx, tenant_id, id).await?;
    Ok(order)
}

async fn load_sales_order(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    id: SalesOrderId,
) -> Result<SalesOrder, InfraError> {
    let row = load_sales_order_row(tx, tenant_id, id, false)
        .await?
        .ok_or_else(|| DomainError::not_found("销售单不存在"))?;
    let mut order = map_sales_order(row)?;
    order.lines = load_sales_lines(tx, tenant_id, id).await?;
    Ok(order)
}

async fn load_purchase_lines(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    order_id: PurchaseOrderId,
) -> Result<Vec<PurchaseOrderLine>, InfraError> {
    let rows = sqlx::query_as::<_, PurchaseOrderLineRow>(
        r#"SELECT id, order_id, product_id, quantity, received_quantity, unit_price
           FROM purchase_order_lines WHERE tenant_id=$1 AND order_id=$2 ORDER BY id"#,
    )
    .bind(tenant_id.as_uuid())
    .bind(order_id.as_uuid())
    .fetch_all(&mut *tx)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| PurchaseOrderLine {
            id: row.id.into(),
            product_id: row.product_id.into(),
            quantity: row.quantity,
            received_quantity: row.received_quantity,
            unit_price: row.unit_price,
        })
        .collect())
}

async fn load_sales_lines(
    tx: &mut PgConnection,
    tenant_id: TenantId,
    order_id: SalesOrderId,
) -> Result<Vec<SalesOrderLine>, InfraError> {
    let rows = sqlx::query_as::<_, SalesOrderLineRow>(
        r#"SELECT id, order_id, product_id, quantity, shipped_quantity, unit_price
           FROM sales_order_lines WHERE tenant_id=$1 AND order_id=$2 ORDER BY id"#,
    )
    .bind(tenant_id.as_uuid())
    .bind(order_id.as_uuid())
    .fetch_all(&mut *tx)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| SalesOrderLine {
            id: row.id.into(),
            product_id: row.product_id.into(),
            quantity: row.quantity,
            shipped_quantity: row.shipped_quantity,
            unit_price: row.unit_price,
        })
        .collect())
}

fn map_purchase_order(row: PurchaseOrderRow) -> Result<PurchaseOrder, InfraError> {
    Ok(PurchaseOrder {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        order_no: row.order_no,
        supplier_id: row.supplier_id.into(),
        warehouse_id: row.warehouse_id.into(),
        status: parse_purchase_status(&row.status)?,
        lines: Vec::new(),
        total_amount: row.total_amount,
        metadata: row.metadata,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

fn map_sales_order(row: SalesOrderRow) -> Result<SalesOrder, InfraError> {
    Ok(SalesOrder {
        id: row.id.into(),
        tenant_id: row.tenant_id.into(),
        order_no: row.order_no,
        customer_id: row.customer_id.into(),
        warehouse_id: row.warehouse_id.into(),
        status: parse_sales_status(&row.status)?,
        lines: Vec::new(),
        total_amount: row.total_amount,
        metadata: row.metadata,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

fn parse_uuid(value: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(value)
        .map_err(|error| AppError::infrastructure(format!("无效引用 ID: {error}")))
}

fn parse_decimal(value: &str) -> Result<Decimal, AppError> {
    value
        .parse::<Decimal>()
        .map_err(|error| AppError::infrastructure(format!("无效事件数量: {error}")))
}
