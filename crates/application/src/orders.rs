use std::sync::Arc;

use rust_decimal::Decimal;

use jxc_contracts::*;
use jxc_domain::{
    Page, PartnerKind, PartnerRepository, ProductId, ProductRepository, PurchaseOrder,
    PurchaseOrderId, PurchaseOrderLine, PurchaseOrderRepository, ReceiptLine, SalesOrder,
    SalesOrderId, SalesOrderLine, SalesOrderRepository, ShipmentLine, StockBalance, StockMovement,
    StockRepository, TenantId, WarehouseId, WarehouseRepository,
};

use crate::{
    ActorContext, AppError, DocumentNumberGenerator, InventoryWritePort, PriceStrategy,
    PurchaseOrderWritePort, SalesOrderWritePort, metadata_or_empty, pagination,
};

pub struct PurchaseService {
    orders: Arc<dyn PurchaseOrderRepository>,
    partners: Arc<dyn PartnerRepository>,
    warehouses: Arc<dyn WarehouseRepository>,
    products: Arc<dyn ProductRepository>,
    writer: Arc<dyn PurchaseOrderWritePort>,
    numbers: Arc<dyn DocumentNumberGenerator>,
    pricing: Arc<dyn PriceStrategy>,
}

impl PurchaseService {
    pub fn new(
        orders: Arc<dyn PurchaseOrderRepository>,
        partners: Arc<dyn PartnerRepository>,
        warehouses: Arc<dyn WarehouseRepository>,
        products: Arc<dyn ProductRepository>,
        writer: Arc<dyn PurchaseOrderWritePort>,
        numbers: Arc<dyn DocumentNumberGenerator>,
        pricing: Arc<dyn PriceStrategy>,
    ) -> Self {
        Self {
            orders,
            partners,
            warehouses,
            products,
            writer,
            numbers,
            pricing,
        }
    }

    pub async fn create(
        &self,
        actor: ActorContext,
        request: CreatePurchaseOrderRequest,
        idempotency_key: &str,
    ) -> Result<PurchaseOrderDto, AppError> {
        if !actor.role.can_manage_purchase() {
            return Err(AppError::Forbidden);
        }
        let supplier = self
            .partners
            .find(actor.tenant_id, request.supplier_id.into())
            .await?
            .ok_or_else(|| AppError::from(jxc_domain::DomainError::not_found("供应商不存在")))?;
        if supplier.kind != PartnerKind::Supplier || !supplier.active {
            return Err(AppError::conflict("供应商不可用"));
        }
        self.warehouses
            .find(actor.tenant_id, request.warehouse_id.into())
            .await?
            .filter(|warehouse| warehouse.active)
            .ok_or_else(|| {
                AppError::from(jxc_domain::DomainError::not_found("仓库不存在或已停用"))
            })?;

        let metadata = metadata_or_empty(request.metadata)?;
        let mut lines = Vec::with_capacity(request.lines.len());
        for line in request.lines {
            let product = self
                .products
                .find(actor.tenant_id, line.product_id.into())
                .await?
                .filter(|product| product.active)
                .ok_or_else(|| {
                    AppError::from(jxc_domain::DomainError::not_found("商品不存在或已停用"))
                })?;
            lines.push(PurchaseOrderLine::new(
                product.id,
                line.quantity,
                self.pricing.resolve(line.unit_price)?,
            )?);
        }
        let mut order = PurchaseOrder::new(
            actor.tenant_id,
            self.numbers.next_purchase(actor.tenant_id),
            supplier.id,
            request.warehouse_id.into(),
            lines,
        )?;
        order.metadata = metadata;
        let event = jxc_domain::DomainEvent::PurchaseOrderCreated {
            tenant_id: order.tenant_id,
            order_id: order.id,
            occurred_at: order.created_at,
        };
        self.writer.create(&order, &event, idempotency_key).await?;
        Ok(purchase_order_dto(order))
    }

    pub async fn submit(
        &self,
        actor: ActorContext,
        id: PurchaseOrderId,
        idempotency_key: &str,
    ) -> Result<PurchaseOrderDto, AppError> {
        if !actor.role.can_manage_purchase() {
            return Err(AppError::Forbidden);
        }
        let mut order = self.load(actor.tenant_id, id).await?;
        let expected_status = order.status;
        order.submit()?;
        self.writer
            .update(&order, expected_status, idempotency_key)
            .await?;
        Ok(purchase_order_dto(order))
    }

    pub async fn cancel(
        &self,
        actor: ActorContext,
        id: PurchaseOrderId,
        idempotency_key: &str,
    ) -> Result<PurchaseOrderDto, AppError> {
        if !actor.role.can_manage_purchase() {
            return Err(AppError::Forbidden);
        }
        let mut order = self.load(actor.tenant_id, id).await?;
        let expected_status = order.status;
        order.cancel()?;
        self.writer
            .update(&order, expected_status, idempotency_key)
            .await?;
        Ok(purchase_order_dto(order))
    }

    pub async fn receive(
        &self,
        actor: ActorContext,
        id: PurchaseOrderId,
        request: ReceivePurchaseRequest,
        idempotency_key: &str,
    ) -> Result<PurchaseOrderDto, AppError> {
        if !actor.role.can_manage_inventory() && !actor.role.can_manage_purchase() {
            return Err(AppError::Forbidden);
        }
        let receipts: Vec<ReceiptLine> = request
            .lines
            .into_iter()
            .map(|line| ReceiptLine {
                line_id: line.line_id.into(),
                quantity: line.quantity,
            })
            .collect();
        let order = self
            .writer
            .receive(actor.tenant_id, id, &receipts, idempotency_key)
            .await?;
        Ok(purchase_order_dto(order))
    }

    pub async fn get(
        &self,
        actor: ActorContext,
        id: PurchaseOrderId,
    ) -> Result<PurchaseOrderDto, AppError> {
        Ok(purchase_order_dto(self.load(actor.tenant_id, id).await?))
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Page<PurchaseOrderDto>, AppError> {
        let page = self
            .orders
            .list(actor.tenant_id, pagination(limit, offset)?)
            .await?;
        Ok(Page {
            items: page.items.into_iter().map(purchase_order_dto).collect(),
            total: page.total,
        })
    }

    async fn load(
        &self,
        tenant_id: TenantId,
        id: PurchaseOrderId,
    ) -> Result<PurchaseOrder, AppError> {
        self.orders
            .find(tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(jxc_domain::DomainError::not_found("采购单不存在")))
    }
}

pub struct SalesService {
    orders: Arc<dyn SalesOrderRepository>,
    partners: Arc<dyn PartnerRepository>,
    warehouses: Arc<dyn WarehouseRepository>,
    products: Arc<dyn ProductRepository>,
    writer: Arc<dyn SalesOrderWritePort>,
    numbers: Arc<dyn DocumentNumberGenerator>,
    pricing: Arc<dyn PriceStrategy>,
}

impl SalesService {
    pub fn new(
        orders: Arc<dyn SalesOrderRepository>,
        partners: Arc<dyn PartnerRepository>,
        warehouses: Arc<dyn WarehouseRepository>,
        products: Arc<dyn ProductRepository>,
        writer: Arc<dyn SalesOrderWritePort>,
        numbers: Arc<dyn DocumentNumberGenerator>,
        pricing: Arc<dyn PriceStrategy>,
    ) -> Self {
        Self {
            orders,
            partners,
            warehouses,
            products,
            writer,
            numbers,
            pricing,
        }
    }

    pub async fn create(
        &self,
        actor: ActorContext,
        request: CreateSalesOrderRequest,
        idempotency_key: &str,
    ) -> Result<SalesOrderDto, AppError> {
        if !actor.role.can_manage_sales() {
            return Err(AppError::Forbidden);
        }
        let customer = self
            .partners
            .find(actor.tenant_id, request.customer_id.into())
            .await?
            .ok_or_else(|| AppError::from(jxc_domain::DomainError::not_found("客户不存在")))?;
        if customer.kind != PartnerKind::Customer || !customer.active {
            return Err(AppError::conflict("客户不可用"));
        }
        self.warehouses
            .find(actor.tenant_id, request.warehouse_id.into())
            .await?
            .filter(|warehouse| warehouse.active)
            .ok_or_else(|| {
                AppError::from(jxc_domain::DomainError::not_found("仓库不存在或已停用"))
            })?;

        let metadata = metadata_or_empty(request.metadata)?;
        let mut lines = Vec::with_capacity(request.lines.len());
        for line in request.lines {
            let product = self
                .products
                .find(actor.tenant_id, line.product_id.into())
                .await?
                .filter(|product| product.active)
                .ok_or_else(|| {
                    AppError::from(jxc_domain::DomainError::not_found("商品不存在或已停用"))
                })?;
            lines.push(SalesOrderLine::new(
                product.id,
                line.quantity,
                self.pricing.resolve(line.unit_price)?,
            )?);
        }
        let mut order = SalesOrder::new(
            actor.tenant_id,
            self.numbers.next_sales(actor.tenant_id),
            customer.id,
            request.warehouse_id.into(),
            lines,
        )?;
        order.metadata = metadata;
        let event = jxc_domain::DomainEvent::SalesOrderCreated {
            tenant_id: order.tenant_id,
            order_id: order.id,
            occurred_at: order.created_at,
        };
        self.writer.create(&order, &event, idempotency_key).await?;
        Ok(sales_order_dto(order))
    }

    pub async fn submit(
        &self,
        actor: ActorContext,
        id: SalesOrderId,
        idempotency_key: &str,
    ) -> Result<SalesOrderDto, AppError> {
        if !actor.role.can_manage_sales() {
            return Err(AppError::Forbidden);
        }
        let mut order = self.load(actor.tenant_id, id).await?;
        let expected_status = order.status;
        order.submit()?;
        self.writer
            .update(&order, expected_status, idempotency_key)
            .await?;
        Ok(sales_order_dto(order))
    }

    pub async fn cancel(
        &self,
        actor: ActorContext,
        id: SalesOrderId,
        idempotency_key: &str,
    ) -> Result<SalesOrderDto, AppError> {
        if !actor.role.can_manage_sales() {
            return Err(AppError::Forbidden);
        }
        let mut order = self.load(actor.tenant_id, id).await?;
        let expected_status = order.status;
        order.cancel()?;
        self.writer
            .update(&order, expected_status, idempotency_key)
            .await?;
        Ok(sales_order_dto(order))
    }

    pub async fn ship(
        &self,
        actor: ActorContext,
        id: SalesOrderId,
        request: ShipSalesRequest,
        idempotency_key: &str,
    ) -> Result<SalesOrderDto, AppError> {
        if !actor.role.can_manage_inventory() && !actor.role.can_manage_sales() {
            return Err(AppError::Forbidden);
        }
        let shipments: Vec<ShipmentLine> = request
            .lines
            .into_iter()
            .map(|line| ShipmentLine {
                line_id: line.line_id.into(),
                quantity: line.quantity,
            })
            .collect();
        let order = self
            .writer
            .ship(actor.tenant_id, id, &shipments, idempotency_key)
            .await?;
        Ok(sales_order_dto(order))
    }

    pub async fn get(
        &self,
        actor: ActorContext,
        id: SalesOrderId,
    ) -> Result<SalesOrderDto, AppError> {
        Ok(sales_order_dto(self.load(actor.tenant_id, id).await?))
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Page<SalesOrderDto>, AppError> {
        let page = self
            .orders
            .list(actor.tenant_id, pagination(limit, offset)?)
            .await?;
        Ok(Page {
            items: page.items.into_iter().map(sales_order_dto).collect(),
            total: page.total,
        })
    }

    async fn load(&self, tenant_id: TenantId, id: SalesOrderId) -> Result<SalesOrder, AppError> {
        self.orders
            .find(tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(jxc_domain::DomainError::not_found("销售单不存在")))
    }
}

pub struct InventoryService {
    stock: Arc<dyn StockRepository>,
    writer: Arc<dyn InventoryWritePort>,
}

impl InventoryService {
    pub fn new(stock: Arc<dyn StockRepository>, writer: Arc<dyn InventoryWritePort>) -> Self {
        Self { stock, writer }
    }

    pub async fn adjust(
        &self,
        actor: ActorContext,
        request: AdjustStockRequest,
        idempotency_key: &str,
    ) -> Result<StockBalanceDto, AppError> {
        if !actor.role.can_manage_inventory() {
            return Err(AppError::Forbidden);
        }
        if request.quantity == Decimal::ZERO {
            return Err(AppError::from(jxc_domain::DomainError::validation(
                "库存调整数量不能为 0",
            )));
        }
        let balance = self
            .writer
            .adjust(
                actor.tenant_id,
                request.warehouse_id.into(),
                request.product_id.into(),
                request.quantity,
                request.note,
                idempotency_key,
            )
            .await?;
        Ok(stock_balance_dto(balance))
    }

    pub async fn list_balances(
        &self,
        actor: ActorContext,
        warehouse_id: Option<WarehouseId>,
        product_id: Option<ProductId>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Page<StockBalanceDto>, AppError> {
        let page = self
            .stock
            .list_balances(
                actor.tenant_id,
                warehouse_id,
                product_id,
                pagination(limit, offset)?,
            )
            .await?;
        Ok(Page {
            items: page.items.into_iter().map(stock_balance_dto).collect(),
            total: page.total,
        })
    }

    pub async fn list_movements(
        &self,
        actor: ActorContext,
        warehouse_id: Option<WarehouseId>,
        product_id: Option<ProductId>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Page<StockMovementDto>, AppError> {
        let page = self
            .stock
            .list_movements(
                actor.tenant_id,
                warehouse_id,
                product_id,
                pagination(limit, offset)?,
            )
            .await?;
        Ok(Page {
            items: page.items.into_iter().map(stock_movement_dto).collect(),
            total: page.total,
        })
    }
}

pub fn purchase_order_dto(order: PurchaseOrder) -> PurchaseOrderDto {
    PurchaseOrderDto {
        id: order.id.as_uuid(),
        order_no: order.order_no,
        supplier_id: order.supplier_id.as_uuid(),
        warehouse_id: order.warehouse_id.as_uuid(),
        status: order.status.as_str().into(),
        lines: order
            .lines
            .into_iter()
            .map(|line| PurchaseOrderLineDto {
                id: line.id.as_uuid(),
                product_id: line.product_id.as_uuid(),
                quantity: line.quantity,
                received_quantity: line.received_quantity,
                unit_price: line.unit_price,
            })
            .collect(),
        total_amount: order.total_amount,
        metadata: order.metadata,
        created_at: order.created_at,
        updated_at: order.updated_at,
    }
}

pub fn sales_order_dto(order: SalesOrder) -> SalesOrderDto {
    SalesOrderDto {
        id: order.id.as_uuid(),
        order_no: order.order_no,
        customer_id: order.customer_id.as_uuid(),
        warehouse_id: order.warehouse_id.as_uuid(),
        status: order.status.as_str().into(),
        lines: order
            .lines
            .into_iter()
            .map(|line| SalesOrderLineDto {
                id: line.id.as_uuid(),
                product_id: line.product_id.as_uuid(),
                quantity: line.quantity,
                shipped_quantity: line.shipped_quantity,
                unit_price: line.unit_price,
            })
            .collect(),
        total_amount: order.total_amount,
        metadata: order.metadata,
        created_at: order.created_at,
        updated_at: order.updated_at,
    }
}

fn stock_balance_dto(balance: StockBalance) -> StockBalanceDto {
    StockBalanceDto {
        warehouse_id: balance.warehouse_id.as_uuid(),
        product_id: balance.product_id.as_uuid(),
        quantity: balance.quantity,
        updated_at: balance.updated_at,
    }
}

fn stock_movement_dto(movement: StockMovement) -> StockMovementDto {
    StockMovementDto {
        id: movement.id.as_uuid(),
        warehouse_id: movement.warehouse_id.as_uuid(),
        product_id: movement.product_id.as_uuid(),
        movement_type: movement.movement_type.as_str().into(),
        quantity: movement.quantity,
        balance_after: movement.balance_after,
        reference_type: movement.reference_type,
        reference_id: movement.reference_id,
        note: movement.note,
        created_at: movement.created_at,
    }
}
