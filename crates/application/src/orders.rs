use std::{
    collections::{HashMap, hash_map::Entry},
    sync::Arc,
};

use rust_decimal::Decimal;

use jxc_contracts::*;
use jxc_domain::{
    NameOwnerKind, Page, PartnerRepository, PartnerRole, ProductId, ProductRepository,
    PurchaseOrder, PurchaseOrderId, PurchaseOrderLine, PurchaseOrderRepository, ReceiptLine,
    SalesOrder, SalesOrderId, SalesOrderLine, SalesOrderRepository, ShipmentLine, StockBalance,
    StockMovement, StockRepository, StockScope, TenantId, WarehouseAccess, WarehouseId,
    WarehouseRepository, WarehouseScopeRepository,
};

use crate::{
    ActorContext, AppError, DocumentNumberGenerator, InventoryWritePort, PriceStrategy,
    PurchaseOrderWritePort, SalesOrderWritePort, pagination,
};

pub struct PurchaseService {
    orders: Arc<dyn PurchaseOrderRepository>,
    partners: Arc<dyn PartnerRepository>,
    warehouses: Arc<dyn WarehouseRepository>,
    products: Arc<dyn ProductRepository>,
    writer: Arc<dyn PurchaseOrderWritePort>,
    numbers: Arc<dyn DocumentNumberGenerator>,
    pricing: Arc<dyn PriceStrategy>,
    catalog: Arc<dyn jxc_domain::CatalogRepository>,
}

impl PurchaseService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        orders: Arc<dyn PurchaseOrderRepository>,
        partners: Arc<dyn PartnerRepository>,
        warehouses: Arc<dyn WarehouseRepository>,
        products: Arc<dyn ProductRepository>,
        writer: Arc<dyn PurchaseOrderWritePort>,
        numbers: Arc<dyn DocumentNumberGenerator>,
        pricing: Arc<dyn PriceStrategy>,
        catalog: Arc<dyn jxc_domain::CatalogRepository>,
    ) -> Self {
        Self {
            orders,
            partners,
            warehouses,
            products,
            writer,
            numbers,
            pricing,
            catalog,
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
        if !supplier.has_role(PartnerRole::Supplier) || !supplier.active {
            return Err(AppError::conflict("供应商不可用"));
        }
        self.warehouses
            .find(actor.tenant_id, request.warehouse_id.into())
            .await?
            .filter(|warehouse| warehouse.active)
            .ok_or_else(|| {
                AppError::from(jxc_domain::DomainError::not_found("仓库不存在或已停用"))
            })?;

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
            let unit = resolve_order_unit(
                self.catalog.as_ref(),
                actor.tenant_id,
                &product,
                line.unit_id.map(Into::into),
            )
            .await?;
            let link = self
                .catalog
                .product_partner_link_for_order(
                    actor.tenant_id,
                    product.id,
                    supplier.id,
                    PartnerRole::Supplier,
                )
                .await?;
            let (partner_product_name, partner_product_code) = link
                .map(|value| (value.product_name, value.product_code))
                .unwrap_or((None, None));
            lines.push(PurchaseOrderLine::with_unit(
                product.id,
                line.quantity,
                self.pricing.resolve(line.unit_price)?,
                &unit,
                partner_product_name,
                partner_product_code,
            )?);
        }
        let order = PurchaseOrder::new(
            actor.tenant_id,
            self.numbers.next_purchase(actor.tenant_id),
            supplier.id,
            request.warehouse_id.into(),
            lines,
        )?;
        let event = jxc_domain::DomainEvent::PurchaseOrderCreated {
            tenant_id: order.tenant_id,
            order_id: order.id,
            occurred_at: order.created_at,
        };
        let order = self.writer.create(&order, &event, idempotency_key).await?;
        self.purchase_response(order).await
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
        let order = self
            .writer
            .submit(actor.tenant_id, id, idempotency_key)
            .await?;
        self.purchase_response(order).await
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
        let order = self
            .writer
            .cancel(actor.tenant_id, id, idempotency_key)
            .await?;
        self.purchase_response(order).await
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
        self.purchase_response(order).await
    }

    pub async fn close_short(
        &self,
        actor: ActorContext,
        id: PurchaseOrderId,
        request: ClosePurchaseShortRequest,
        idempotency_key: &str,
    ) -> Result<PurchaseOrderDto, AppError> {
        if !actor.role.can_manage_inventory() && !actor.role.can_manage_purchase() {
            return Err(AppError::Forbidden);
        }
        let order = self
            .writer
            .close_short(
                actor.tenant_id,
                id,
                actor.user_id,
                &request.reason,
                idempotency_key,
            )
            .await?;
        self.purchase_response(order).await
    }

    pub async fn get(
        &self,
        actor: ActorContext,
        id: PurchaseOrderId,
    ) -> Result<PurchaseOrderDto, AppError> {
        self.purchase_response(self.load(actor.tenant_id, id).await?)
            .await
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
        let mut items = Vec::with_capacity(page.items.len());
        for order in page.items {
            items.push(self.purchase_response(order).await?);
        }
        Ok(Page {
            items,
            total: page.total,
        })
    }

    async fn purchase_response(&self, order: PurchaseOrder) -> Result<PurchaseOrderDto, AppError> {
        let supplier_display_name = self
            .partner_display_name(order.tenant_id, order.supplier_id)
            .await?;
        let warehouse_display_name = self
            .warehouse_display_name(order.tenant_id, order.warehouse_id)
            .await?;
        let mut product_names = HashMap::new();
        for line in &order.lines {
            if let Entry::Vacant(entry) = product_names.entry(line.product_id) {
                entry.insert(
                    self.product_display_name(order.tenant_id, line.product_id)
                        .await?,
                );
            }
        }
        let mut dto = purchase_order_dto(order);
        dto.supplier_display_name = supplier_display_name;
        dto.warehouse_display_name = warehouse_display_name;
        for line in &mut dto.lines {
            line.product_display_name = product_names
                .get(&line.product_id.into())
                .cloned()
                .flatten();
        }
        Ok(dto)
    }

    async fn partner_display_name(
        &self,
        tenant_id: TenantId,
        id: jxc_domain::PartnerId,
    ) -> Result<Option<String>, AppError> {
        if let Some(name) = preferred_name(
            self.catalog.as_ref(),
            tenant_id,
            NameOwnerKind::Partner,
            id.as_uuid(),
        )
        .await?
        {
            return Ok(Some(name));
        }
        Ok(self
            .partners
            .find(tenant_id, id)
            .await?
            .map(|partner| partner.name))
    }

    async fn warehouse_display_name(
        &self,
        tenant_id: TenantId,
        id: WarehouseId,
    ) -> Result<Option<String>, AppError> {
        if let Some(name) = preferred_name(
            self.catalog.as_ref(),
            tenant_id,
            NameOwnerKind::Warehouse,
            id.as_uuid(),
        )
        .await?
        {
            return Ok(Some(name));
        }
        Ok(self
            .warehouses
            .find(tenant_id, id)
            .await?
            .map(|warehouse| warehouse.name))
    }

    async fn product_display_name(
        &self,
        tenant_id: TenantId,
        id: ProductId,
    ) -> Result<Option<String>, AppError> {
        if let Some(name) = preferred_name(
            self.catalog.as_ref(),
            tenant_id,
            NameOwnerKind::Product,
            id.as_uuid(),
        )
        .await?
        {
            return Ok(Some(name));
        }
        Ok(self
            .products
            .find(tenant_id, id)
            .await?
            .map(|product| product.name))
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
    catalog: Arc<dyn jxc_domain::CatalogRepository>,
}

impl SalesService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        orders: Arc<dyn SalesOrderRepository>,
        partners: Arc<dyn PartnerRepository>,
        warehouses: Arc<dyn WarehouseRepository>,
        products: Arc<dyn ProductRepository>,
        writer: Arc<dyn SalesOrderWritePort>,
        numbers: Arc<dyn DocumentNumberGenerator>,
        pricing: Arc<dyn PriceStrategy>,
        catalog: Arc<dyn jxc_domain::CatalogRepository>,
    ) -> Self {
        Self {
            orders,
            partners,
            warehouses,
            products,
            writer,
            numbers,
            pricing,
            catalog,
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
        if !customer.has_role(PartnerRole::Customer) || !customer.active {
            return Err(AppError::conflict("客户不可用"));
        }
        self.warehouses
            .find(actor.tenant_id, request.warehouse_id.into())
            .await?
            .filter(|warehouse| warehouse.active)
            .ok_or_else(|| {
                AppError::from(jxc_domain::DomainError::not_found("仓库不存在或已停用"))
            })?;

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
            let unit = resolve_order_unit(
                self.catalog.as_ref(),
                actor.tenant_id,
                &product,
                line.unit_id.map(Into::into),
            )
            .await?;
            let link = self
                .catalog
                .product_partner_link_for_order(
                    actor.tenant_id,
                    product.id,
                    customer.id,
                    PartnerRole::Customer,
                )
                .await?;
            let (partner_product_name, partner_product_code) = link
                .map(|value| (value.product_name, value.product_code))
                .unwrap_or((None, None));
            lines.push(SalesOrderLine::with_unit(
                product.id,
                line.quantity,
                self.pricing.resolve(line.unit_price)?,
                &unit,
                partner_product_name,
                partner_product_code,
            )?);
        }
        let order = SalesOrder::new(
            actor.tenant_id,
            self.numbers.next_sales(actor.tenant_id),
            customer.id,
            request.warehouse_id.into(),
            lines,
        )?;
        let event = jxc_domain::DomainEvent::SalesOrderCreated {
            tenant_id: order.tenant_id,
            order_id: order.id,
            occurred_at: order.created_at,
        };
        let order = self.writer.create(&order, &event, idempotency_key).await?;
        self.sales_response(order).await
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
        let order = self
            .writer
            .submit(actor.tenant_id, id, idempotency_key)
            .await?;
        self.sales_response(order).await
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
        let order = self
            .writer
            .cancel(actor.tenant_id, id, idempotency_key)
            .await?;
        self.sales_response(order).await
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
        self.sales_response(order).await
    }

    pub async fn get(
        &self,
        actor: ActorContext,
        id: SalesOrderId,
    ) -> Result<SalesOrderDto, AppError> {
        self.sales_response(self.load(actor.tenant_id, id).await?)
            .await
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
        let mut items = Vec::with_capacity(page.items.len());
        for order in page.items {
            items.push(self.sales_response(order).await?);
        }
        Ok(Page {
            items,
            total: page.total,
        })
    }

    async fn sales_response(&self, order: SalesOrder) -> Result<SalesOrderDto, AppError> {
        let customer_display_name = self
            .partner_display_name(order.tenant_id, order.customer_id)
            .await?;
        let warehouse_display_name = self
            .warehouse_display_name(order.tenant_id, order.warehouse_id)
            .await?;
        let mut product_names = HashMap::new();
        for line in &order.lines {
            if let Entry::Vacant(entry) = product_names.entry(line.product_id) {
                entry.insert(
                    self.product_display_name(order.tenant_id, line.product_id)
                        .await?,
                );
            }
        }
        let mut dto = sales_order_dto(order);
        dto.customer_display_name = customer_display_name;
        dto.warehouse_display_name = warehouse_display_name;
        for line in &mut dto.lines {
            line.product_display_name = product_names
                .get(&line.product_id.into())
                .cloned()
                .flatten();
        }
        Ok(dto)
    }

    async fn partner_display_name(
        &self,
        tenant_id: TenantId,
        id: jxc_domain::PartnerId,
    ) -> Result<Option<String>, AppError> {
        if let Some(name) = preferred_name(
            self.catalog.as_ref(),
            tenant_id,
            NameOwnerKind::Partner,
            id.as_uuid(),
        )
        .await?
        {
            return Ok(Some(name));
        }
        Ok(self
            .partners
            .find(tenant_id, id)
            .await?
            .map(|partner| partner.name))
    }

    async fn warehouse_display_name(
        &self,
        tenant_id: TenantId,
        id: WarehouseId,
    ) -> Result<Option<String>, AppError> {
        if let Some(name) = preferred_name(
            self.catalog.as_ref(),
            tenant_id,
            NameOwnerKind::Warehouse,
            id.as_uuid(),
        )
        .await?
        {
            return Ok(Some(name));
        }
        Ok(self
            .warehouses
            .find(tenant_id, id)
            .await?
            .map(|warehouse| warehouse.name))
    }

    async fn product_display_name(
        &self,
        tenant_id: TenantId,
        id: ProductId,
    ) -> Result<Option<String>, AppError> {
        if let Some(name) = preferred_name(
            self.catalog.as_ref(),
            tenant_id,
            NameOwnerKind::Product,
            id.as_uuid(),
        )
        .await?
        {
            return Ok(Some(name));
        }
        Ok(self
            .products
            .find(tenant_id, id)
            .await?
            .map(|product| product.name))
    }

    async fn load(&self, tenant_id: TenantId, id: SalesOrderId) -> Result<SalesOrder, AppError> {
        self.orders
            .find(tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(jxc_domain::DomainError::not_found("销售单不存在")))
    }
}

async fn preferred_name(
    catalog: &dyn jxc_domain::CatalogRepository,
    tenant_id: TenantId,
    owner_kind: NameOwnerKind,
    owner_id: uuid::Uuid,
) -> Result<Option<String>, AppError> {
    Ok(catalog
        .display_alias(tenant_id, owner_kind, owner_id)
        .await?
        .map(|alias| alias.name))
}

async fn resolve_order_unit(
    catalog: &dyn jxc_domain::CatalogRepository,
    tenant_id: TenantId,
    product: &jxc_domain::Product,
    unit_id: Option<jxc_domain::ProductUnitId>,
) -> Result<jxc_domain::ProductUnit, AppError> {
    let id = unit_id.unwrap_or(product.base_unit_id);
    catalog
        .unit(tenant_id, id)
        .await?
        .filter(|unit| unit.product_id == product.id && unit.active)
        .ok_or_else(|| {
            AppError::from(jxc_domain::DomainError::validation(
                "商品单位不存在、已停用或不属于该商品",
            ))
        })
}

pub struct InventoryService {
    stock: Arc<dyn StockRepository>,
    writer: Arc<dyn InventoryWritePort>,
    warehouse_scopes: Arc<dyn WarehouseScopeRepository>,
}

impl InventoryService {
    pub fn new(
        stock: Arc<dyn StockRepository>,
        writer: Arc<dyn InventoryWritePort>,
        warehouse_scopes: Arc<dyn WarehouseScopeRepository>,
    ) -> Self {
        Self {
            stock,
            writer,
            warehouse_scopes,
        }
    }

    async fn access(&self, actor: &ActorContext) -> Result<Vec<WarehouseAccess>, AppError> {
        Ok(self
            .warehouse_scopes
            .effective_access(actor.tenant_id, actor.user_id, actor.role)
            .await?)
    }

    async fn require_write(
        &self,
        actor: &ActorContext,
        warehouse_id: WarehouseId,
    ) -> Result<(), AppError> {
        let access = self.access(actor).await?;
        if access
            .iter()
            .any(|item| item.warehouse_id == warehouse_id && item.can_write)
        {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    fn read_scope(
        access: &[WarehouseAccess],
        requested: Option<WarehouseId>,
    ) -> Result<StockScope, AppError> {
        if let Some(requested) = requested
            && !access
                .iter()
                .any(|item| item.warehouse_id == requested && item.effective_read())
        {
            return Err(AppError::Forbidden);
        }
        Ok(StockScope::restricted(
            access
                .iter()
                .filter(|item| item.effective_read())
                .map(|item| item.warehouse_id),
        ))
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
        self.require_write(&actor, request.warehouse_id.into())
            .await?;
        let balance = self
            .writer
            .adjust(
                actor.tenant_id,
                request.warehouse_id.into(),
                request.product_id.into(),
                request.quantity,
                request.unit_id.map(Into::into),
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
        let access = self.access(&actor).await?;
        let scope = Self::read_scope(&access, warehouse_id)?;
        let page = self
            .stock
            .list_balances(
                actor.tenant_id,
                warehouse_id,
                product_id,
                &scope,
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
        let access = self.access(&actor).await?;
        let scope = Self::read_scope(&access, warehouse_id)?;
        let page = self
            .stock
            .list_movements(
                actor.tenant_id,
                warehouse_id,
                product_id,
                &scope,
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
        supplier_display_name: None,
        warehouse_id: order.warehouse_id.as_uuid(),
        warehouse_display_name: None,
        status: order.status.as_str().into(),
        lines: order
            .lines
            .into_iter()
            .map(|line| PurchaseOrderLineDto {
                id: line.id.as_uuid(),
                product_id: line.product_id.as_uuid(),
                product_display_name: None,
                quantity: line.quantity,
                received_quantity: line.received_quantity,
                unit_price: line.unit_price,
                unit_id: line.unit_id.map(|id| id.as_uuid()),
                unit_name_snapshot: line.unit_name_snapshot,
                unit_factor: line.unit_factor,
                base_quantity: line.base_quantity,
                received_base_quantity: line.received_base_quantity,
                remaining_quantity: line.quantity - line.received_quantity,
                remaining_base_quantity: line.base_quantity - line.received_base_quantity,
                partner_product_name: line.partner_product_name,
                partner_product_code: line.partner_product_code,
            })
            .collect(),
        total_amount: order.total_amount,
        close_reason: order.close_reason,
        closed_at: order.closed_at,
        closed_by: order.closed_by.map(|id| id.as_uuid()),
        created_at: order.created_at,
        updated_at: order.updated_at,
    }
}

pub fn sales_order_dto(order: SalesOrder) -> SalesOrderDto {
    SalesOrderDto {
        id: order.id.as_uuid(),
        order_no: order.order_no,
        customer_id: order.customer_id.as_uuid(),
        customer_display_name: None,
        warehouse_id: order.warehouse_id.as_uuid(),
        warehouse_display_name: None,
        status: order.status.as_str().into(),
        lines: order
            .lines
            .into_iter()
            .map(|line| SalesOrderLineDto {
                id: line.id.as_uuid(),
                product_id: line.product_id.as_uuid(),
                product_display_name: None,
                quantity: line.quantity,
                shipped_quantity: line.shipped_quantity,
                unit_price: line.unit_price,
                unit_id: line.unit_id.map(|id| id.as_uuid()),
                unit_name_snapshot: line.unit_name_snapshot,
                unit_factor: line.unit_factor,
                base_quantity: line.base_quantity,
                shipped_base_quantity: line.shipped_base_quantity,
                partner_product_name: line.partner_product_name,
                partner_product_code: line.partner_product_code,
            })
            .collect(),
        total_amount: order.total_amount,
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
        input_quantity: movement.input_quantity,
        unit_id: movement.unit_id.map(|id| id.as_uuid()),
        unit_name_snapshot: movement.unit_name_snapshot,
        unit_factor: movement.unit_factor,
        balance_after: movement.balance_after,
        reference_type: movement.reference_type,
        reference_id: movement.reference_id,
        note: movement.note,
        created_at: movement.created_at,
    }
}
