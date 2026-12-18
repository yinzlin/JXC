use std::{
    collections::{HashMap, hash_map::Entry},
    sync::Arc,
};

use chrono::Utc;
use rust_decimal::Decimal;

use jxc_contracts::*;
use jxc_domain::{
    NameOwnerKind, Page, PartnerRepository, PartnerRole, PriceListKind, PriceResolution,
    PriceSource, ProductId, ProductRepository, PurchaseOrder, PurchaseOrderId, PurchaseOrderLine,
    PurchaseOrderRepository, ReceiptLine, SalesOrder, SalesOrderId, SalesOrderLine,
    SalesOrderRepository, ShipmentLine, SkuId, StockBalance, StockMovement, StockRepository,
    StockScope, TenantId, WarehouseAccess, WarehouseId, WarehouseRepository,
    WarehouseScopeRepository,
};

use crate::{
    ActorContext, AppError, DocumentNumberGenerator, InventoryWritePort, PriceListService,
    PriceStrategy, PurchaseOrderWritePort, SalesOrderWritePort, pagination,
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
    price_lists: Option<Arc<PriceListService>>,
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
            price_lists: None,
        }
    }

    pub fn with_price_lists(mut self, price_lists: Arc<PriceListService>) -> Self {
        self.price_lists = Some(price_lists);
        self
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
        let mut resolutions = Vec::with_capacity(request.lines.len());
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
            let at = Utc::now();
            let (price, resolution) = resolve_order_price(
                self.price_lists.as_deref(),
                self.catalog.as_ref(),
                self.pricing.as_ref(),
                actor.tenant_id,
                PriceListKind::Purchase,
                product.id,
                supplier.id,
                PartnerRole::Supplier,
                at,
                line.unit_price,
            )
            .await?;
            let created = PurchaseOrderLine::with_unit(
                product.id,
                line.quantity,
                price,
                &unit,
                partner_product_name,
                partner_product_code,
            )?;
            resolutions.push((created.id.as_uuid(), resolution));
            lines.push(created);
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
        if let Some(price_lists) = &self.price_lists {
            for (line_id, resolution) in resolutions {
                price_lists
                    .save_snapshot(
                        actor.tenant_id,
                        PriceListKind::Purchase,
                        order.id.as_uuid(),
                        line_id,
                        &resolution,
                        order.created_at,
                    )
                    .await?;
            }
        }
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
        let tenant_id = order.tenant_id;
        let order_id = order.id.as_uuid();
        let mut dto = purchase_order_dto(order);
        dto.supplier_display_name = supplier_display_name;
        dto.warehouse_display_name = warehouse_display_name;
        for line in &mut dto.lines {
            line.product_display_name = product_names
                .get(&line.product_id.into())
                .cloned()
                .flatten();
        }
        if let Some(price_lists) = &self.price_lists {
            let snapshots = price_lists
                .snapshots(tenant_id, PriceListKind::Purchase, order_id)
                .await?;
            apply_snapshots(&mut dto.lines, snapshots);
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
    price_lists: Option<Arc<PriceListService>>,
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
            price_lists: None,
        }
    }

    pub fn with_price_lists(mut self, price_lists: Arc<PriceListService>) -> Self {
        self.price_lists = Some(price_lists);
        self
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
        let mut resolutions = Vec::with_capacity(request.lines.len());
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
            let at = Utc::now();
            let (price, resolution) = resolve_order_price(
                self.price_lists.as_deref(),
                self.catalog.as_ref(),
                self.pricing.as_ref(),
                actor.tenant_id,
                PriceListKind::Sales,
                product.id,
                customer.id,
                PartnerRole::Customer,
                at,
                line.unit_price,
            )
            .await?;
            let created = SalesOrderLine::with_unit(
                product.id,
                line.quantity,
                price,
                &unit,
                partner_product_name,
                partner_product_code,
            )?;
            resolutions.push((created.id.as_uuid(), resolution));
            lines.push(created);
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
        if let Some(price_lists) = &self.price_lists {
            for (line_id, resolution) in resolutions {
                price_lists
                    .save_snapshot(
                        actor.tenant_id,
                        PriceListKind::Sales,
                        order.id.as_uuid(),
                        line_id,
                        &resolution,
                        order.created_at,
                    )
                    .await?;
            }
        }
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
        let tenant_id = order.tenant_id;
        let order_id = order.id.as_uuid();
        let mut dto = sales_order_dto(order);
        dto.customer_display_name = customer_display_name;
        dto.warehouse_display_name = warehouse_display_name;
        for line in &mut dto.lines {
            line.product_display_name = product_names
                .get(&line.product_id.into())
                .cloned()
                .flatten();
        }
        if let Some(price_lists) = &self.price_lists {
            let snapshots = price_lists
                .snapshots(tenant_id, PriceListKind::Sales, order_id)
                .await?;
            apply_snapshots(&mut dto.lines, snapshots);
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
                price_source: None,
                price_list_id: None,
                price_list_code: None,
                price_list_name: None,
                price_rule: None,
                resolved_price: None,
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
                price_source: None,
                price_list_id: None,
                price_list_code: None,
                price_list_name: None,
                price_rule: None,
                resolved_price: None,
            })
            .collect(),
        total_amount: order.total_amount,
        created_at: order.created_at,
        updated_at: order.updated_at,
    }
}

#[allow(clippy::too_many_arguments)]
async fn resolve_order_price(
    price_lists: Option<&PriceListService>,
    catalog: &dyn jxc_domain::CatalogRepository,
    default_pricing: &dyn PriceStrategy,
    tenant_id: TenantId,
    kind: PriceListKind,
    product_id: ProductId,
    partner_id: jxc_domain::PartnerId,
    partner_role: PartnerRole,
    at: chrono::DateTime<Utc>,
    requested_price: Decimal,
) -> Result<(Decimal, PriceResolution), AppError> {
    let input_price = default_pricing.resolve(requested_price)?;
    let Some(price_lists) = price_lists else {
        return Ok((input_price, input_resolution(input_price)));
    };
    let Some(binding) = catalog.product_sku_binding(tenant_id, product_id).await? else {
        return Ok((input_price, input_resolution(input_price)));
    };
    let resolution = price_lists
        .resolve_for_order(
            tenant_id,
            kind,
            SkuId::from(binding.sku_id.as_uuid()),
            partner_id,
            partner_role,
            None,
            at,
            requested_price,
        )
        .await?;
    Ok((resolution.price, resolution))
}

fn input_resolution(price: Decimal) -> PriceResolution {
    PriceResolution {
        price,
        source: PriceSource::Input,
        price_list_id: None,
        price_list_code: None,
        price_list_name: None,
        priority: 0,
        rule: "input".into(),
    }
}

trait SnapshotCarrier {
    fn line_id(&self) -> uuid::Uuid;
    fn set_price_snapshot(&mut self, snapshot: &PriceSnapshotDto);
}

macro_rules! impl_snapshot_carrier {
    ($dto:ty) => {
        impl SnapshotCarrier for $dto {
            fn line_id(&self) -> uuid::Uuid {
                self.id
            }

            fn set_price_snapshot(&mut self, snapshot: &PriceSnapshotDto) {
                self.price_source = Some(snapshot.price_source.clone());
                self.price_list_id = snapshot.price_list_id.clone();
                self.price_list_code = snapshot.price_list_code.clone();
                self.price_list_name = snapshot.price_list_name.clone();
                self.price_rule = snapshot.rule.clone();
                self.resolved_price = Some(snapshot.resolved_price);
            }
        }
    };
}

impl_snapshot_carrier!(PurchaseOrderLineDto);
impl_snapshot_carrier!(SalesOrderLineDto);

fn apply_snapshots<T: SnapshotCarrier>(lines: &mut [T], snapshots: Vec<PriceSnapshotDto>) {
    let by_line: HashMap<uuid::Uuid, PriceSnapshotDto> = snapshots
        .into_iter()
        .filter_map(|snapshot| {
            snapshot
                .line_id
                .parse::<uuid::Uuid>()
                .ok()
                .map(|id| (id, snapshot))
        })
        .collect();
    for line in lines {
        if let Some(snapshot) = by_line.get(&line.line_id()) {
            line.set_price_snapshot(snapshot);
        }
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
