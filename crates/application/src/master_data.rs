use std::sync::Arc;

use jxc_contracts::*;
use jxc_domain::{
    Page, Partner, PartnerKind, PartnerRepository, Product, ProductId, ProductRepository,
    Warehouse, WarehouseId, WarehouseRepository,
};

use crate::{
    ActorContext, AppError, MasterDataWritePort, metadata_or_empty, pagination, require_admin,
};

pub struct MasterDataService {
    products: Arc<dyn ProductRepository>,
    warehouses: Arc<dyn WarehouseRepository>,
    partners: Arc<dyn PartnerRepository>,
    writer: Arc<dyn MasterDataWritePort>,
}

impl MasterDataService {
    pub fn new(
        products: Arc<dyn ProductRepository>,
        warehouses: Arc<dyn WarehouseRepository>,
        partners: Arc<dyn PartnerRepository>,
        writer: Arc<dyn MasterDataWritePort>,
    ) -> Self {
        Self {
            products,
            warehouses,
            partners,
            writer,
        }
    }

    pub async fn create_product(
        &self,
        actor: ActorContext,
        request: CreateProductRequest,
        idempotency_key: &str,
    ) -> Result<ProductDto, AppError> {
        require_admin(actor.role)?;
        let product = Product::new(
            actor.tenant_id,
            request.sku,
            request.name,
            request.specification,
            request.unit,
            metadata_or_empty(request.metadata)?,
        )?;
        let product = self
            .writer
            .create_product(&product, idempotency_key)
            .await?;
        Ok(product_dto(product))
    }

    pub async fn update_product(
        &self,
        actor: ActorContext,
        id: ProductId,
        request: UpdateProductRequest,
        idempotency_key: &str,
    ) -> Result<ProductDto, AppError> {
        require_admin(actor.role)?;
        let mut product = self
            .products
            .find(actor.tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(jxc_domain::DomainError::not_found("商品不存在")))?;
        product.update(
            request.name,
            request.specification,
            request.unit,
            request.active,
            metadata_or_empty(request.metadata)?,
        )?;
        let product = self
            .writer
            .update_product(&product, idempotency_key)
            .await?;
        Ok(product_dto(product))
    }

    /// 删除基础资料采用安全软删除：保留历史单据引用，同时禁止继续参与新业务。
    pub async fn delete_product(
        &self,
        actor: ActorContext,
        id: ProductId,
        idempotency_key: &str,
    ) -> Result<ProductDto, AppError> {
        let product = self.get_product(actor, id).await?;
        self.update_product(
            actor,
            id,
            UpdateProductRequest {
                name: product.name,
                specification: product.specification,
                unit: product.unit,
                active: false,
                metadata: product.metadata,
            },
            idempotency_key,
        )
        .await
    }

    pub async fn list_products(
        &self,
        actor: ActorContext,
        keyword: Option<String>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Page<ProductDto>, AppError> {
        let page = self
            .products
            .list(
                actor.tenant_id,
                keyword.as_deref(),
                pagination(limit, offset)?,
            )
            .await?;
        Ok(Page {
            items: page.items.into_iter().map(product_dto).collect(),
            total: page.total,
        })
    }

    pub async fn get_product(
        &self,
        actor: ActorContext,
        id: ProductId,
    ) -> Result<ProductDto, AppError> {
        let product = self
            .products
            .find(actor.tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(jxc_domain::DomainError::not_found("商品不存在")))?;
        Ok(product_dto(product))
    }

    pub async fn create_warehouse(
        &self,
        actor: ActorContext,
        request: CreateWarehouseRequest,
        idempotency_key: &str,
    ) -> Result<WarehouseDto, AppError> {
        require_admin(actor.role)?;
        let warehouse =
            Warehouse::new(actor.tenant_id, request.code, request.name, request.address)?;
        let warehouse = self
            .writer
            .create_warehouse(&warehouse, idempotency_key)
            .await?;
        Ok(warehouse_dto(warehouse))
    }

    pub async fn update_warehouse(
        &self,
        actor: ActorContext,
        id: WarehouseId,
        request: UpdateWarehouseRequest,
        idempotency_key: &str,
    ) -> Result<WarehouseDto, AppError> {
        require_admin(actor.role)?;
        let mut warehouse = self
            .warehouses
            .find(actor.tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(jxc_domain::DomainError::not_found("仓库不存在")))?;
        warehouse.update(request.name, request.address, request.active)?;
        let warehouse = self
            .writer
            .update_warehouse(&warehouse, idempotency_key)
            .await?;
        Ok(warehouse_dto(warehouse))
    }

    pub async fn delete_warehouse(
        &self,
        actor: ActorContext,
        id: WarehouseId,
        idempotency_key: &str,
    ) -> Result<WarehouseDto, AppError> {
        let warehouse = self.get_warehouse(actor, id).await?;
        self.update_warehouse(
            actor,
            id,
            UpdateWarehouseRequest {
                name: warehouse.name,
                address: warehouse.address,
                active: false,
            },
            idempotency_key,
        )
        .await
    }

    pub async fn list_warehouses(
        &self,
        actor: ActorContext,
        keyword: Option<String>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Page<WarehouseDto>, AppError> {
        let page = self
            .warehouses
            .list(
                actor.tenant_id,
                keyword.as_deref(),
                pagination(limit, offset)?,
            )
            .await?;
        Ok(Page {
            items: page.items.into_iter().map(warehouse_dto).collect(),
            total: page.total,
        })
    }

    pub async fn get_warehouse(
        &self,
        actor: ActorContext,
        id: WarehouseId,
    ) -> Result<WarehouseDto, AppError> {
        let warehouse = self
            .warehouses
            .find(actor.tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(jxc_domain::DomainError::not_found("仓库不存在")))?;
        Ok(warehouse_dto(warehouse))
    }

    pub async fn create_partner(
        &self,
        actor: ActorContext,
        request: CreatePartnerRequest,
        idempotency_key: &str,
    ) -> Result<PartnerDto, AppError> {
        require_admin(actor.role)?;
        let kind = parse_partner_kind(&request.kind)?;
        let partner = Partner::new(
            actor.tenant_id,
            kind,
            request.code,
            request.name,
            request.contact_name,
            request.phone,
        )?;
        let partner = self
            .writer
            .create_partner(&partner, idempotency_key)
            .await?;
        Ok(partner_dto(partner))
    }

    pub async fn update_partner(
        &self,
        actor: ActorContext,
        id: jxc_domain::PartnerId,
        request: UpdatePartnerRequest,
        idempotency_key: &str,
    ) -> Result<PartnerDto, AppError> {
        require_admin(actor.role)?;
        let mut partner = self
            .partners
            .find(actor.tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(jxc_domain::DomainError::not_found("往来单位不存在")))?;
        partner.update(
            request.name,
            request.contact_name,
            request.phone,
            request.active,
        )?;
        let partner = self
            .writer
            .update_partner(&partner, idempotency_key)
            .await?;
        Ok(partner_dto(partner))
    }

    pub async fn delete_partner(
        &self,
        actor: ActorContext,
        id: jxc_domain::PartnerId,
        idempotency_key: &str,
    ) -> Result<PartnerDto, AppError> {
        let partner = self.get_partner(actor, id).await?;
        self.update_partner(
            actor,
            id,
            UpdatePartnerRequest {
                name: partner.name,
                contact_name: partner.contact_name,
                phone: partner.phone,
                active: false,
            },
            idempotency_key,
        )
        .await
    }

    pub async fn get_partner(
        &self,
        actor: ActorContext,
        id: jxc_domain::PartnerId,
    ) -> Result<PartnerDto, AppError> {
        let partner = self
            .partners
            .find(actor.tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(jxc_domain::DomainError::not_found("往来单位不存在")))?;
        Ok(partner_dto(partner))
    }

    pub async fn list_partners(
        &self,
        actor: ActorContext,
        kind: Option<String>,
        keyword: Option<String>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Page<PartnerDto>, AppError> {
        let kind = kind.as_deref().map(parse_partner_kind).transpose()?;
        let page = self
            .partners
            .list(
                actor.tenant_id,
                kind,
                keyword.as_deref(),
                pagination(limit, offset)?,
            )
            .await?;
        Ok(Page {
            items: page.items.into_iter().map(partner_dto).collect(),
            total: page.total,
        })
    }
}

pub fn parse_partner_kind(value: &str) -> Result<PartnerKind, AppError> {
    match value {
        "customer" => Ok(PartnerKind::Customer),
        "supplier" => Ok(PartnerKind::Supplier),
        _ => Err(AppError::from(jxc_domain::DomainError::validation(
            "kind 必须是 customer 或 supplier",
        ))),
    }
}

fn product_dto(product: Product) -> ProductDto {
    ProductDto {
        id: product.id.as_uuid(),
        sku: product.sku,
        name: product.name,
        specification: product.specification,
        unit: product.unit,
        active: product.active,
        metadata: product.metadata,
        created_at: product.created_at,
        updated_at: product.updated_at,
    }
}

fn warehouse_dto(warehouse: Warehouse) -> WarehouseDto {
    WarehouseDto {
        id: warehouse.id.as_uuid(),
        code: warehouse.code,
        name: warehouse.name,
        address: warehouse.address,
        active: warehouse.active,
        created_at: warehouse.created_at,
        updated_at: warehouse.updated_at,
    }
}

fn partner_dto(partner: Partner) -> PartnerDto {
    PartnerDto {
        id: partner.id.as_uuid(),
        kind: partner.kind.as_str().into(),
        code: partner.code,
        name: partner.name,
        contact_name: partner.contact_name,
        phone: partner.phone,
        active: partner.active,
        created_at: partner.created_at,
        updated_at: partner.updated_at,
    }
}
