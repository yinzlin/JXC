use std::collections::HashMap;
use std::sync::Arc;

use jxc_contracts::*;
use jxc_domain::{
    Alias, AliasId, AliasType, BarcodeType, CatalogQuery, CatalogRepository, Category, CategoryId,
    CategoryKind, DomainError, FoundationRepository, Goods, GoodsDeleteMode, GoodsFlags,
    GoodsRepository, GoodsSyncField, NameOwnerKind, OldProductGoodsSummary, Page, Partner,
    PartnerId, PartnerKind, PartnerRepository, PartnerRole, Price6, Product, ProductBarcode,
    ProductBarcodeId, ProductId, ProductPartnerLink, ProductPartnerLinkId, ProductRepository,
    ProductUnit, ProductUnitId, Qty4, Rate6, Sku, SkuGenerator, SkuSequenceStatus,
    StubSkuGenerator, Warehouse, WarehouseId, WarehouseRepository,
};

use crate::{
    ActorContext, AppError, CatalogWritePort, CategoryWritePort, MasterDataWritePort,
    ProductBarcodeWritePort, ProductPartnerLinkWritePort, ProductUnitWritePort, pagination,
    require_admin,
};

fn parse_goods_sync_fields(values: &[String]) -> Result<Vec<GoodsSyncField>, AppError> {
    values
        .iter()
        .map(|value| match value.as_str() {
            "name" => Ok(GoodsSyncField::Name),
            "unit" => Ok(GoodsSyncField::Unit),
            "active" => Ok(GoodsSyncField::Active),
            "specification" => Ok(GoodsSyncField::Specification),
            "category_id" => Ok(GoodsSyncField::Category),
            "image_url" => Ok(GoodsSyncField::Image),
            "reference_purchase_price" => Ok(GoodsSyncField::ReferencePurchasePrice),
            "reference_sale_price" => Ok(GoodsSyncField::ReferenceSalePrice),
            other => {
                Err(DomainError::validation(format!("不支持的共享物料同步字段: {other}")).into())
            }
        })
        .collect()
}

pub struct MasterDataService {
    products: Arc<dyn ProductRepository>,
    goods: Option<Arc<dyn GoodsRepository>>,
    warehouses: Arc<dyn WarehouseRepository>,
    partners: Arc<dyn PartnerRepository>,
    catalog: Arc<dyn CatalogRepository>,
    writer: Arc<dyn MasterDataWritePort>,
    foundation: Option<Arc<dyn FoundationRepository>>,
    sku_gen: Arc<dyn SkuGenerator>,
}

impl MasterDataService {
    pub fn new(
        products: Arc<dyn ProductRepository>,
        warehouses: Arc<dyn WarehouseRepository>,
        partners: Arc<dyn PartnerRepository>,
        catalog: Arc<dyn CatalogRepository>,
        writer: Arc<dyn MasterDataWritePort>,
    ) -> Self {
        Self::new_with_sku_gen(
            products,
            warehouses,
            partners,
            catalog,
            writer,
            None,
            Arc::new(StubSkuGenerator),
        )
    }

    pub fn new_with_foundation(
        products: Arc<dyn ProductRepository>,
        warehouses: Arc<dyn WarehouseRepository>,
        partners: Arc<dyn PartnerRepository>,
        catalog: Arc<dyn CatalogRepository>,
        writer: Arc<dyn MasterDataWritePort>,
        foundation: Arc<dyn FoundationRepository>,
    ) -> Self {
        Self::new_with_sku_gen(
            products,
            warehouses,
            partners,
            catalog,
            writer,
            Some(foundation),
            Arc::new(StubSkuGenerator),
        )
    }

    /// PR1 新增：显式注入 SKU 生成器（PR2 上线后生产用 PG/SQLite 真实现）。
    /// foundation 可选，生产环境注入它以启用商品/仓库/往来单位字段的交叉校验。
    pub fn new_with_sku_gen(
        products: Arc<dyn ProductRepository>,
        warehouses: Arc<dyn WarehouseRepository>,
        partners: Arc<dyn PartnerRepository>,
        catalog: Arc<dyn CatalogRepository>,
        writer: Arc<dyn MasterDataWritePort>,
        foundation: Option<Arc<dyn FoundationRepository>>,
        sku_gen: Arc<dyn SkuGenerator>,
    ) -> Self {
        Self {
            products,
            goods: None,
            warehouses,
            partners,
            catalog,
            writer,
            foundation,
            sku_gen,
        }
    }

    pub fn with_goods_repository(mut self, goods: Arc<dyn GoodsRepository>) -> Self {
        self.goods = Some(goods);
        self
    }

    async fn validate_product_references(
        &self,
        tenant_id: jxc_domain::TenantId,
        attributes: &jxc_domain::ProductAttributes,
    ) -> Result<(), AppError> {
        if let (Some(repository), Some(id)) = (&self.foundation, attributes.unit_group_id) {
            let group = repository
                .unit_group(tenant_id, id)
                .await?
                .ok_or_else(|| AppError::validation("单位组不存在或不属于当前租户"))?;
            if !group.active {
                return Err(AppError::validation("单位组已停用"));
            }
        }
        Ok(())
    }

    async fn validate_warehouse_references(
        &self,
        tenant_id: jxc_domain::TenantId,
        attributes: &jxc_domain::WarehouseAttributes,
    ) -> Result<(), AppError> {
        if let (Some(repository), Some(id)) = (&self.foundation, attributes.manager_id) {
            let employee = repository
                .employee(tenant_id, id)
                .await?
                .ok_or_else(|| AppError::validation("仓库负责人不存在或不属于当前租户"))?;
            if !employee.active {
                return Err(AppError::validation("仓库负责人已停用"));
            }
        }
        Ok(())
    }

    async fn validate_partner_references(
        &self,
        tenant_id: jxc_domain::TenantId,
        attributes: &jxc_domain::PartnerAttributes,
    ) -> Result<(), AppError> {
        if let (Some(repository), Some(id)) = (&self.foundation, attributes.region_id) {
            let entry = repository
                .dictionary_entry(tenant_id, id)
                .await?
                .ok_or_else(|| AppError::validation("地区不存在或不属于当前租户"))?;
            if entry.dictionary_type != jxc_domain::DictionaryType::Region || !entry.active {
                return Err(AppError::validation("地区字典无效或已停用"));
            }
        }
        Ok(())
    }

    pub async fn create_product(
        &self,
        actor: ActorContext,
        request: CreateProductRequest,
        idempotency_key: &str,
    ) -> Result<ProductDto, AppError> {
        require_admin(actor.role)?;
        let image_url = normalize_image_url(request.image_url);
        self.validate_category(
            actor.tenant_id,
            CategoryKind::Product,
            request.category_id.map(Into::into),
        )
        .await?;

        // PR1：如果前端显式传了 sku 且非空（兼容现有手动输入场景），直接用；
        // 否则调用 SKU 生成器自动分配（PR1 里是 Stub 返回固定 "10000000"，PR2 上线真正实现）。
        let sku = if request.sku.trim().is_empty() {
            self.sku_gen.next(actor.tenant_id).await?
        } else {
            request.sku.clone()
        };

        let product = Product::new_with_category(
            actor.tenant_id,
            sku,
            request.name,
            request.specification,
            request.unit,
            request.category_id.map(Into::into),
        )?;
        let mut product = product;
        product.attributes = request.attributes.normalized();
        product.image_url = image_url;
        product.attributes.validate()?;
        self.validate_product_references(actor.tenant_id, &product.attributes)
            .await?;
        let product = if request.create_shared_goods {
            let goods_repository = self
                .goods
                .as_ref()
                .ok_or_else(|| AppError::infrastructure("共享物料仓储未配置，无法创建新版商品"))?;
            let reference_purchase_price = product
                .attributes
                .reference_purchase_price
                .map(Price6::from_decimal)
                .transpose()?;
            let reference_sale_price = product
                .attributes
                .reference_sale_price
                .map(Price6::from_decimal)
                .transpose()?;
            let minimum_stock = product
                .attributes
                .minimum_stock
                .map(Qty4::from_decimal)
                .transpose()?;
            let maximum_stock = product
                .attributes
                .maximum_stock
                .map(Qty4::from_decimal)
                .transpose()?;
            let tax_rate = Rate6::from_decimal(product.attributes.tax_rate)?;
            let flags = GoodsFlags {
                purchase_allowed: product.attributes.purchase_allowed,
                sales_allowed: product.attributes.sales_allowed,
                production_consumable: product.attributes.production_consumable,
                manufactured: product.attributes.manufactured,
                track_inventory: product.attributes.track_inventory,
                allow_negative_stock: product.attributes.allow_negative_stock,
                ..GoodsFlags::default()
            };
            let mut goods = Goods::new(
                actor.tenant_id,
                product.sku.clone(),
                product.name.clone(),
                product.specification.clone(),
                product.unit.clone(),
                product.category_id,
                flags,
            )?;
            goods.image_url = product.image_url.clone();
            goods.reference_purchase_price = reference_purchase_price;
            goods.reference_sale_price = reference_sale_price;
            goods.minimum_stock = minimum_stock;
            goods.maximum_stock = maximum_stock;
            goods.tax_rate = tax_rate;
            goods.note = product.attributes.note.clone();
            goods.created_at = product.created_at;
            goods.updated_at = product.updated_at;
            let mut sku = Sku::new(
                actor.tenant_id,
                goods.id,
                product.sku.clone(),
                product.unit.clone(),
                Rate6::from_raw(1_000_000),
                None,
                None,
            )?;
            sku.created_at = product.created_at;
            sku.updated_at = product.updated_at;
            goods_repository
                .create_legacy_product_with_default_sku(
                    &product,
                    &goods,
                    &sku,
                    actor.user_id,
                    idempotency_key,
                )
                .await?
        } else {
            self.writer
                .create_product(&product, actor.user_id, idempotency_key)
                .await?
        };
        self.get_product(actor, product.id).await
    }

    pub async fn update_product(
        &self,
        actor: ActorContext,
        id: ProductId,
        request: UpdateProductRequest,
        idempotency_key: &str,
    ) -> Result<ProductDto, AppError> {
        require_admin(actor.role)?;
        let sync_fields = request
            .sync_goods_fields
            .as_deref()
            .map(parse_goods_sync_fields)
            .transpose()?;
        let mut product = self
            .products
            .find(actor.tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(jxc_domain::DomainError::not_found("商品不存在")))?;
        let category_id = request.category_id.map(Into::into);
        if category_id != product.category_id {
            self.validate_category(actor.tenant_id, CategoryKind::Product, category_id)
                .await?;
        }
        if let Some(attributes) = request.attributes {
            product.attributes = attributes.normalized();
            product.attributes.validate()?;
        }
        product.update_with_category(
            request.name,
            request.specification,
            request.unit,
            request.active,
            category_id,
        )?;
        product.image_url = normalize_image_url(request.image_url);
        self.validate_product_references(actor.tenant_id, &product.attributes)
            .await?;
        let product = self
            .writer
            .update_product(
                &product,
                Some(actor.user_id),
                request.sync_to_goods,
                sync_fields.as_deref(),
                idempotency_key,
            )
            .await?;
        self.get_product(actor, product.id).await
    }

    /// 删除旧商品：
    /// - 如果 v2 goods 仓储已启用，先查绑定的 goods，根据 delete_impact 自动选 Physical 或 Business 模式。
    ///   - Physical：零业务引用时硬删除 goods+skus，级联清子表，置空可空 FK。
    ///   - Business：有业务引用时停用 goods+skus，置空可空 FK，保留历史单据可追溯。
    ///
    ///   两种模式均写 goods/sku 删除审计，并同步停用旧商品自身。
    /// - v1 模式（无 goods 仓储）下保持原软删除行为。
    pub async fn delete_product(
        &self,
        actor: ActorContext,
        id: ProductId,
        idempotency_key: &str,
    ) -> Result<ProductDto, AppError> {
        require_admin(actor.role)?;
        let product = self
            .products
            .find(actor.tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("商品不存在")))?;

        if let Some(goods_repo) = &self.goods {
            // 找 product 绑定的 goods（product → sku → goods）
            if let Some(binding) = goods_repo
                .find_binding_for_product(actor.tenant_id, id)
                .await?
                && let Some(sku) = goods_repo.find_sku(actor.tenant_id, binding.sku_id).await?
            {
                let goods_id = sku.goods_id;
                // 绑定表一行对应一个旧商品；SKU 可被多个旧商品共享。必须按
                // “同一 goods 下是否还有其他旧商品”判断，不能只比较 SKU ID。
                let goods_skus = goods_repo
                    .list_skus(actor.tenant_id, Some(goods_id))
                    .await?;
                let sku_ids: std::collections::BTreeSet<_> =
                    goods_skus.iter().map(|item| item.id).collect();
                // 只要同一 goods 下还有其他旧商品绑定，就不能删除或停用共享
                // goods。不能按 legacy products.active 判断：绑定后的展示
                // 状态取自 goods.active，且 inactive 商品的绑定仍是历史引用。
                let other_bound_products = goods_repo
                    .list_product_sku_bindings(actor.tenant_id)
                    .await?
                    .into_iter()
                    .filter(|other| other.product_id != id && sku_ids.contains(&other.sku_id))
                    .count();
                if other_bound_products > 0 {
                    // goods 是共享主数据。删除其中一个旧商品载体不得停用或解绑
                    // 其他旧商品正在使用的 goods/SKU；先解除当前商品的桥接与共享
                    // 展示列，再停用旧商品，否则读取时 active 会被 goods 覆盖。
                    goods_repo
                        .detach_product_from_goods(actor.tenant_id, id)
                        .await?;
                    return self
                        .deactivate_legacy_product_only(actor, id, product, idempotency_key)
                        .await;
                }
                let impact = goods_repo.delete_impact(actor.tenant_id, goods_id).await?;
                let mode = if impact.allows_physical_delete() {
                    GoodsDeleteMode::Physical
                } else {
                    GoodsDeleteMode::Business
                };
                goods_repo
                    .delete_goods(
                        actor.tenant_id,
                        goods_id,
                        mode,
                        actor.user_id,
                        &format!("{idempotency_key}:goods-delete"),
                    )
                    .await?;
            }
        }

        // 旧商品自身停用（v1/v2 均执行）
        self.deactivate_legacy_product_only(actor, id, product, idempotency_key)
            .await
    }

    async fn deactivate_legacy_product_only(
        &self,
        actor: ActorContext,
        id: ProductId,
        product: Product,
        idempotency_key: &str,
    ) -> Result<ProductDto, AppError> {
        self.update_product(
            actor,
            id,
            UpdateProductRequest {
                name: product.name,
                specification: product.specification,
                unit: product.unit,
                active: false,
                category_id: product.category_id.map(|id| id.as_uuid()),
                attributes: Some(product.attributes),
                image_url: product.image_url,
                sync_to_goods: false, // 仅停用旧载体，不回写共享 goods
                sync_goods_fields: None,
            },
            idempotency_key,
        )
        .await
    }

    pub async fn list_products(
        &self,
        actor: ActorContext,
        keyword: Option<String>,
        category_id: Option<CategoryId>,
        include_descendants: bool,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Page<ProductDto>, AppError> {
        let page = self
            .catalog
            .search_products(
                actor.tenant_id,
                &CatalogQuery {
                    keyword,
                    category_id,
                    include_descendants,
                    roles: None,
                },
                pagination(limit, offset)?,
            )
            .await?;
        let product_ids: Vec<_> = page.items.iter().map(|product| product.id).collect();
        let shared_goods = if let Some(goods) = &self.goods {
            goods
                .find_goods_specs_for_products(actor.tenant_id, &product_ids)
                .await?
                .into_iter()
                .map(|summary| (summary.product_id, summary))
                .collect::<HashMap<_, _>>()
        } else {
            HashMap::new()
        };
        let mut items = Vec::with_capacity(page.items.len());
        for product in page.items {
            // 存在绑定即覆盖物料展示字段；NULL 规格/分类不能回退到旧商品残留值。
            let shared = shared_goods.get(&product.id).cloned();
            let mut dto = self.product_response(product).await?;
            if let Some(shared) = shared {
                apply_shared_goods_to_product_dto(&mut dto, &shared);
            }
            // 列表不返回图片：本地图片以 data URL 存储时体积较大，只在商品详情中按需返回。
            dto.image_url = None;
            items.push(dto);
        }
        Ok(Page {
            items,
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
        let mut dto = self.product_response(product).await?;
        if let Some(goods) = &self.goods
            && let Some(shared) = goods
                .find_goods_specs_for_products(actor.tenant_id, &[id])
                .await?
                .into_iter()
                .next()
        {
            apply_shared_goods_to_product_dto(&mut dto, &shared);
        }
        Ok(dto)
    }

    pub async fn create_warehouse(
        &self,
        actor: ActorContext,
        request: CreateWarehouseRequest,
        idempotency_key: &str,
    ) -> Result<WarehouseDto, AppError> {
        require_admin(actor.role)?;
        self.validate_category(
            actor.tenant_id,
            CategoryKind::Warehouse,
            request.category_id.map(Into::into),
        )
        .await?;
        let warehouse = Warehouse::new_with_category(
            actor.tenant_id,
            request.code,
            request.name,
            request.address,
            request.category_id.map(Into::into),
        )?;
        let mut warehouse = warehouse;
        warehouse.attributes = request.attributes.normalized();
        warehouse.attributes.validate()?;
        self.validate_warehouse_references(actor.tenant_id, &warehouse.attributes)
            .await?;
        let warehouse = self
            .writer
            .create_warehouse(&warehouse, idempotency_key)
            .await?;
        self.warehouse_response(warehouse).await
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
        let category_id = request.category_id.map(Into::into);
        if category_id != warehouse.category_id {
            self.validate_category(actor.tenant_id, CategoryKind::Warehouse, category_id)
                .await?;
        }
        if let Some(attributes) = request.attributes {
            warehouse.attributes = attributes.normalized();
            warehouse.attributes.validate()?;
        }
        warehouse.update_with_category(
            request.name,
            request.address,
            request.active,
            category_id,
        )?;
        self.validate_warehouse_references(actor.tenant_id, &warehouse.attributes)
            .await?;
        let warehouse = self
            .writer
            .update_warehouse(&warehouse, Some(actor.user_id), idempotency_key)
            .await?;
        self.warehouse_response(warehouse).await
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
                category_id: warehouse.category_id,
                attributes: Some(warehouse.attributes),
            },
            idempotency_key,
        )
        .await
    }

    pub async fn list_warehouses(
        &self,
        actor: ActorContext,
        keyword: Option<String>,
        category_id: Option<CategoryId>,
        include_descendants: bool,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Page<WarehouseDto>, AppError> {
        let page = self
            .catalog
            .search_warehouses(
                actor.tenant_id,
                &CatalogQuery {
                    keyword,
                    category_id,
                    include_descendants,
                    roles: None,
                },
                pagination(limit, offset)?,
            )
            .await?;
        let mut items = Vec::with_capacity(page.items.len());
        for warehouse in page.items {
            items.push(self.warehouse_response(warehouse).await?);
        }
        Ok(Page {
            items,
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
        self.warehouse_response(warehouse).await
    }

    pub async fn create_partner(
        &self,
        actor: ActorContext,
        request: CreatePartnerRequest,
        idempotency_key: &str,
    ) -> Result<PartnerDto, AppError> {
        require_admin(actor.role)?;
        self.validate_category(
            actor.tenant_id,
            CategoryKind::Partner,
            request.category_id.map(Into::into),
        )
        .await?;
        let kind = parse_partner_kind(&request.kind)?;
        let roles = request
            .roles
            .map(|roles| parse_partner_roles(&roles))
            .transpose()?
            .unwrap_or_else(|| {
                std::collections::BTreeSet::from([jxc_domain::PartnerRole::from_kind(kind)])
            });
        let partner = Partner::new_with_roles_and_category(
            actor.tenant_id,
            roles,
            request.code,
            request.name,
            request.contact_name,
            request.phone,
            request.category_id.map(Into::into),
        )?;
        let mut partner = partner;
        partner.attributes = request.attributes.normalized();
        partner.attributes.validate()?;
        self.validate_partner_references(actor.tenant_id, &partner.attributes)
            .await?;
        let partner = self
            .writer
            .create_partner(&partner, idempotency_key)
            .await?;
        self.partner_response(partner).await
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
        let category_id = request.category_id.map(Into::into);
        if category_id != partner.category_id {
            self.validate_category(actor.tenant_id, CategoryKind::Partner, category_id)
                .await?;
        }
        if let Some(attributes) = request.attributes {
            partner.attributes = attributes.normalized();
            partner.attributes.validate()?;
        }
        partner.update_with_roles_and_category(
            request.name,
            request.contact_name,
            request.phone,
            request.active,
            request
                .roles
                .map(|roles| parse_partner_roles(&roles))
                .transpose()?
                .unwrap_or_else(|| partner.roles.clone()),
            category_id,
        )?;
        self.validate_partner_references(actor.tenant_id, &partner.attributes)
            .await?;
        let partner = self
            .writer
            .update_partner(&partner, Some(actor.user_id), idempotency_key)
            .await?;
        self.partner_response(partner).await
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
                roles: Some(
                    partner
                        .roles
                        .iter()
                        .map(|role| role.as_str().to_string())
                        .collect(),
                ),
                category_id: partner.category_id,
                attributes: Some(partner.attributes),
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
        self.partner_response(partner).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn list_partners(
        &self,
        actor: ActorContext,
        kind: Option<String>,
        roles: Option<Vec<String>>,
        keyword: Option<String>,
        category_id: Option<CategoryId>,
        include_descendants: bool,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Page<PartnerDto>, AppError> {
        let kind = kind.as_deref().map(parse_partner_kind).transpose()?;
        let roles = roles
            .map(|values| parse_partner_roles(&values))
            .transpose()?;
        let mut query = CatalogQuery {
            keyword,
            category_id,
            include_descendants,
            roles,
        };
        if let Some(kind) = kind
            && query.roles.is_none()
        {
            query.roles = Some(std::collections::BTreeSet::from([PartnerRole::from_kind(
                kind,
            )]));
        }
        let page = self
            .catalog
            .search_partners(actor.tenant_id, &query, pagination(limit, offset)?)
            .await?;
        let mut items = Vec::with_capacity(page.items.len());
        for partner in page.items {
            items.push(self.partner_response(partner).await?);
        }
        Ok(Page {
            items,
            total: page.total,
        })
    }

    async fn product_response(&self, product: Product) -> Result<ProductDto, AppError> {
        let display = self
            .catalog
            .display_alias(
                product.tenant_id,
                NameOwnerKind::Product,
                product.id.as_uuid(),
            )
            .await?;
        Ok(product_dto(product, display))
    }

    async fn warehouse_response(&self, warehouse: Warehouse) -> Result<WarehouseDto, AppError> {
        let display = self
            .catalog
            .display_alias(
                warehouse.tenant_id,
                NameOwnerKind::Warehouse,
                warehouse.id.as_uuid(),
            )
            .await?;
        Ok(warehouse_dto(warehouse, display))
    }

    async fn partner_response(&self, partner: Partner) -> Result<PartnerDto, AppError> {
        let display = self
            .catalog
            .display_alias(
                partner.tenant_id,
                NameOwnerKind::Partner,
                partner.id.as_uuid(),
            )
            .await?;
        Ok(partner_dto(partner, display))
    }
}

pub struct CatalogService {
    catalog: Arc<dyn CatalogRepository>,
    writer: Arc<dyn CatalogWritePort>,
    products: Arc<dyn ProductRepository>,
    partners: Arc<dyn PartnerRepository>,
    warehouses: Arc<dyn WarehouseRepository>,
    /// 可选：旧商品→物料桥接 goods 仓储。
    goods: Option<Arc<dyn jxc_domain::GoodsRepository>>,
}

impl CatalogService {
    pub fn new(
        catalog: Arc<dyn CatalogRepository>,
        writer: Arc<dyn CatalogWritePort>,
        products: Arc<dyn ProductRepository>,
        partners: Arc<dyn PartnerRepository>,
        warehouses: Arc<dyn WarehouseRepository>,
    ) -> Self {
        Self {
            catalog,
            writer,
            products,
            partners,
            warehouses,
            goods: None,
        }
    }

    pub fn with_goods_repository(mut self, goods: Arc<dyn jxc_domain::GoodsRepository>) -> Self {
        self.goods = Some(goods);
        self
    }

    pub async fn list_categories(
        &self,
        actor: ActorContext,
        kind: CategoryKind,
    ) -> Result<Vec<CategoryDto>, AppError> {
        let categories = self.catalog.categories(actor.tenant_id, kind).await?;
        Ok(categories.into_iter().map(category_dto).collect())
    }

    pub async fn create_category(
        &self,
        actor: ActorContext,
        request: CreateCategoryRequest,
        key: &str,
    ) -> Result<CategoryDto, AppError> {
        require_admin(actor.role)?;
        let kind = parse_category_kind(&request.kind)?;
        let mut categories = self.catalog.categories(actor.tenant_id, kind).await?;
        let category = Category::new(
            actor.tenant_id,
            kind,
            request.parent_id.map(Into::into),
            request.code,
            request.name,
            request.sort_order,
        )?;
        jxc_domain::validate_category_parent(&categories, kind, category.parent_id)?;
        categories.push(category.clone());
        jxc_domain::validate_category_tree(&categories)?;
        Ok(category_dto(
            CategoryWritePort::create(self.writer.as_ref(), &category, key).await?,
        ))
    }

    pub async fn update_category(
        &self,
        actor: ActorContext,
        kind: CategoryKind,
        id: CategoryId,
        request: UpdateCategoryRequest,
        key: &str,
    ) -> Result<CategoryDto, AppError> {
        require_admin(actor.role)?;
        let mut categories = self.catalog.categories(actor.tenant_id, kind).await?;
        let index = categories
            .iter()
            .position(|category| category.id == id)
            .ok_or_else(|| DomainError::not_found("分类不存在或不属于当前租户"))?;
        jxc_domain::validate_category_parent(&categories, kind, request.parent_id.map(Into::into))?;
        categories[index].update(
            request.parent_id.map(Into::into),
            request.name,
            request.sort_order,
            request.active,
        )?;
        jxc_domain::validate_category_tree(&categories)?;
        Ok(category_dto(
            CategoryWritePort::update(self.writer.as_ref(), &categories[index], key).await?,
        ))
    }

    pub async fn delete_category(
        &self,
        actor: ActorContext,
        kind: CategoryKind,
        id: CategoryId,
        key: &str,
    ) -> Result<(), AppError> {
        require_admin(actor.role)?;
        CategoryWritePort::delete(self.writer.as_ref(), actor.tenant_id, kind, id, key).await
    }

    pub async fn reorder_category(
        &self,
        actor: ActorContext,
        kind: CategoryKind,
        category_id: CategoryId,
        sibling_id: CategoryId,
        key: &str,
    ) -> Result<Vec<CategoryDto>, AppError> {
        require_admin(actor.role)?;
        Ok(self
            .writer
            .reorder(actor.tenant_id, kind, category_id, sibling_id, key)
            .await?
            .into_iter()
            .map(category_dto)
            .collect())
    }

    pub async fn list_units(
        &self,
        actor: ActorContext,
        product_id: ProductId,
    ) -> Result<Vec<ProductUnitDto>, AppError> {
        self.require_product(actor.tenant_id, product_id).await?;
        Ok(self
            .catalog
            .units(actor.tenant_id, product_id)
            .await?
            .into_iter()
            .map(product_unit_dto)
            .collect())
    }

    pub async fn create_unit(
        &self,
        actor: ActorContext,
        product_id: ProductId,
        request: CreateProductUnitRequest,
        key: &str,
    ) -> Result<ProductUnitDto, AppError> {
        require_admin(actor.role)?;
        let product = self.require_product(actor.tenant_id, product_id).await?;
        if !product.active {
            return Err(DomainError::validation("商品已停用").into());
        }
        let unit = ProductUnit::new(
            actor.tenant_id,
            product_id,
            request.name,
            request.factor_to_base,
            false,
        )?;
        Ok(product_unit_dto(
            ProductUnitWritePort::create(self.writer.as_ref(), &unit, key).await?,
        ))
    }

    pub async fn update_unit(
        &self,
        actor: ActorContext,
        product_id: ProductId,
        unit_id: ProductUnitId,
        request: UpdateProductUnitRequest,
        key: &str,
    ) -> Result<ProductUnitDto, AppError> {
        require_admin(actor.role)?;
        let mut unit = self
            .catalog
            .unit(actor.tenant_id, unit_id)
            .await?
            .ok_or_else(|| DomainError::not_found("商品单位不存在或不属于当前租户"))?;
        if unit.product_id != product_id {
            return Err(DomainError::validation("商品单位不属于该商品").into());
        }
        unit.update(request.name, request.factor_to_base, request.active)?;
        Ok(product_unit_dto(
            ProductUnitWritePort::update(self.writer.as_ref(), &unit, key).await?,
        ))
    }

    pub async fn list_product_barcodes(
        &self,
        actor: ActorContext,
        product_id: ProductId,
    ) -> Result<Vec<ProductBarcodeDto>, AppError> {
        self.require_product(actor.tenant_id, product_id).await?;
        Ok(self
            .catalog
            .barcodes(actor.tenant_id, product_id)
            .await?
            .into_iter()
            .map(product_barcode_dto)
            .collect())
    }

    pub async fn create_product_barcode(
        &self,
        actor: ActorContext,
        product_id: ProductId,
        request: CreateProductBarcodeRequest,
        key: &str,
    ) -> Result<ProductBarcodeDto, AppError> {
        require_admin(actor.role)?;
        let product = self.require_product(actor.tenant_id, product_id).await?;
        if !product.active {
            return Err(DomainError::validation("商品已停用").into());
        }
        let code_type = BarcodeType::parse(&request.code_type)?;
        let mut barcode =
            ProductBarcode::new(actor.tenant_id, product_id, code_type, request.code_value)?;
        if let Some(sku_id) = request.sku_id {
            let sku_id = sku_id.into();
            let binding = self
                .catalog
                .product_sku_binding(actor.tenant_id, product_id)
                .await?
                .ok_or_else(|| {
                    DomainError::validation("旧商品尚未绑定 SKU，不能指定新模型条码归属")
                })?;
            if binding.sku_id != sku_id {
                return Err(DomainError::validation("指定 SKU 与旧商品绑定不一致").into());
            }
            barcode.sku_id = Some(sku_id);
        } else {
            // 旧页面省略 sku_id 时，自动按绑定回填（旧→新桥接）
            self.bridge_sku_id_for_product(actor.tenant_id, product_id, |sid| {
                barcode.sku_id = Some(sid);
            })
            .await?;
        }
        barcode.set_validity(request.valid_from, request.valid_to)?;
        barcode.set_primary(request.is_primary)?;
        Ok(product_barcode_dto(
            ProductBarcodeWritePort::create_barcode(
                self.writer.as_ref(),
                &barcode,
                actor.user_id,
                key,
            )
            .await?,
        ))
    }

    pub async fn update_product_barcode(
        &self,
        actor: ActorContext,
        product_id: ProductId,
        barcode_id: ProductBarcodeId,
        request: UpdateProductBarcodeRequest,
        key: &str,
    ) -> Result<ProductBarcodeDto, AppError> {
        require_admin(actor.role)?;
        let mut barcode = self
            .catalog
            .barcode(actor.tenant_id, barcode_id)
            .await?
            .ok_or_else(|| DomainError::not_found("条码不存在或不属于当前租户"))?;
        if barcode.product_id != product_id {
            return Err(DomainError::validation("条码不属于该商品").into());
        }
        barcode.update(
            BarcodeType::parse(&request.code_type)?,
            request.code_value,
            request.active,
            request.is_primary,
        )?;
        barcode.set_validity(request.valid_from, request.valid_to)?;
        Ok(product_barcode_dto(
            ProductBarcodeWritePort::update_barcode(
                self.writer.as_ref(),
                &barcode,
                actor.user_id,
                key,
            )
            .await?,
        ))
    }

    pub async fn delete_product_barcode(
        &self,
        actor: ActorContext,
        product_id: ProductId,
        barcode_id: ProductBarcodeId,
        key: &str,
    ) -> Result<(), AppError> {
        require_admin(actor.role)?;
        let barcode = self
            .catalog
            .barcode(actor.tenant_id, barcode_id)
            .await?
            .ok_or_else(|| DomainError::not_found("条码不存在或不属于当前租户"))?;
        if barcode.product_id != product_id {
            return Err(DomainError::validation("条码不属于该商品").into());
        }
        ProductBarcodeWritePort::delete_barcode(
            self.writer.as_ref(),
            actor.tenant_id,
            barcode_id,
            actor.user_id,
            key,
        )
        .await
    }

    pub async fn resolve_product_by_barcode(
        &self,
        actor: ActorContext,
        code_value: &str,
    ) -> Result<ProductDto, AppError> {
        let normalized = normalize_barcode_lookup(code_value)?;
        let barcode = self
            .catalog
            .active_barcode_by_code(actor.tenant_id, &normalized)
            .await?
            .ok_or_else(|| DomainError::not_found("未找到匹配的启用条码"))?;
        let product = self
            .products
            .find(actor.tenant_id, barcode.product_id)
            .await?
            .ok_or_else(|| DomainError::not_found("条码关联的商品不存在"))?;
        if !product.active {
            return Err(DomainError::validation("条码关联的商品已停用").into());
        }
        let display = self
            .catalog
            .display_alias(
                product.tenant_id,
                NameOwnerKind::Product,
                product.id.as_uuid(),
            )
            .await?;
        Ok(product_dto(product, display))
    }

    pub async fn export_product_barcodes(
        &self,
        actor: ActorContext,
    ) -> Result<Vec<ProductBarcodeExportRow>, AppError> {
        require_admin(actor.role)?;
        Ok(self
            .catalog
            .all_barcodes_with_sku(actor.tenant_id)
            .await?
            .into_iter()
            .map(|(barcode, sku)| ProductBarcodeExportRow {
                product_sku: sku,
                code_type: barcode.code_type.as_str().into(),
                code_value: barcode.code_value,
                is_primary: barcode.is_primary,
                active: barcode.active,
                valid_from: barcode.valid_from,
                valid_to: barcode.valid_to,
            })
            .collect())
    }

    pub async fn import_product_barcodes(
        &self,
        actor: ActorContext,
        request: ProductBarcodeImportRequest,
        key: &str,
    ) -> Result<ProductBarcodeImportReport, AppError> {
        require_admin(actor.role)?;
        let mut conflicts = Vec::new();
        let mut prepared = Vec::new();
        let mut created = 0usize;
        let mut updated = 0usize;
        let mut seen_codes = HashMap::<String, usize>::new();
        let mut primary_products = HashMap::<ProductId, usize>::new();

        for (index, row) in request.rows.into_iter().enumerate() {
            let row_number = index + 1;
            let mut conflict = |message: String| {
                conflicts.push(ProductBarcodeImportConflict {
                    row: row_number,
                    product_sku: row.product_sku.clone(),
                    code_value: row.code_value.clone(),
                    message,
                });
            };
            let sku = row.product_sku.trim();
            if sku.is_empty() {
                conflict("商品 SKU 不能为空".into());
                continue;
            }
            let product = match self.products.find_by_sku(actor.tenant_id, sku).await? {
                Some(product) => product,
                None => {
                    conflict("商品 SKU 不存在或不属于当前租户".into());
                    continue;
                }
            };
            if !product.active {
                conflict("商品已停用".into());
                continue;
            }
            let code_type = match BarcodeType::parse(&row.code_type) {
                Ok(code_type) => code_type,
                Err(error) => {
                    conflict(error.to_string());
                    continue;
                }
            };
            let code_value = match jxc_domain::normalize_barcode(code_type, &row.code_value) {
                Ok(value) => value,
                Err(error) => {
                    conflict(error.to_string());
                    continue;
                }
            };
            if let Some(first_row) = seen_codes.insert(code_value.clone(), row_number) {
                conflict(format!("条码与第 {first_row} 行重复"));
                continue;
            }
            if row.is_primary && !row.active {
                conflict("主条码必须处于启用状态".into());
                continue;
            }
            if row.is_primary
                && let Some(first_row) = primary_products.insert(product.id, row_number)
            {
                conflict(format!("同一商品的主码与第 {first_row} 行冲突"));
                continue;
            }
            let existing = self
                .catalog
                .barcode_by_code(actor.tenant_id, &code_value)
                .await?;
            let mut barcode = match existing {
                Some(existing) if existing.product_id != product.id => {
                    conflict("该条码已分配给其他商品".into());
                    continue;
                }
                Some(existing) => {
                    updated += 1;
                    existing
                }
                None => {
                    created += 1;
                    match ProductBarcode::new(
                        actor.tenant_id,
                        product.id,
                        code_type,
                        code_value.clone(),
                    ) {
                        Ok(barcode) => barcode,
                        Err(error) => {
                            conflict(error.to_string());
                            continue;
                        }
                    }
                }
            };
            if let Err(error) =
                barcode.update(code_type, code_value.clone(), row.active, row.is_primary)
            {
                conflict(error.to_string());
                continue;
            }
            if let Err(error) = barcode.set_validity(row.valid_from, row.valid_to) {
                conflict(error.to_string());
                continue;
            }
            prepared.push(barcode);
        }

        if !conflicts.is_empty() {
            return Ok(ProductBarcodeImportReport {
                created: 0,
                updated: 0,
                conflicts,
            });
        }
        let applied = ProductBarcodeWritePort::import_barcodes(
            self.writer.as_ref(),
            actor.tenant_id,
            &prepared,
            actor.user_id,
            key,
        )
        .await?;
        if !applied {
            return Ok(ProductBarcodeImportReport::default());
        }
        Ok(ProductBarcodeImportReport {
            created,
            updated,
            conflicts,
        })
    }

    pub async fn list_aliases(
        &self,
        actor: ActorContext,
        owner_kind: NameOwnerKind,
        owner_id: uuid::Uuid,
        goods_id: Option<uuid::Uuid>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Page<AliasDto>, AppError> {
        self.require_owner(actor.tenant_id, owner_kind, owner_id)
            .await?;
        let page = self
            .catalog
            .aliases(
                actor.tenant_id,
                owner_kind,
                owner_id,
                goods_id.map(Into::into),
                pagination(limit, offset)?,
            )
            .await?;
        Ok(Page {
            items: page.items.into_iter().map(alias_dto).collect(),
            total: page.total,
        })
    }

    pub async fn create_alias(
        &self,
        actor: ActorContext,
        owner_kind: NameOwnerKind,
        owner_id: uuid::Uuid,
        request: CreateAliasRequest,
        key: &str,
    ) -> Result<AliasDto, AppError> {
        require_admin(actor.role)?;
        self.require_owner(actor.tenant_id, owner_kind, owner_id)
            .await?;
        let alias_type = match request.alias_type.as_deref().unwrap_or("name") {
            "name" => AliasType::Name,
            "code" => AliasType::Code,
            _ => return Err(DomainError::validation("别名类型必须是 name 或 code").into()),
        };
        let mut alias = Alias::new_with_type(
            actor.tenant_id,
            owner_kind,
            owner_id,
            alias_type,
            request.name,
        )?;
        // owner_kind=product 时自动回填绑定 goods_id（旧商品→新物料桥接）
        if owner_kind == NameOwnerKind::Product {
            self.bridge_goods_id_for_product(actor.tenant_id, owner_id.into(), |gid| {
                alias.goods_id = Some(gid);
            })
            .await?;
        }
        Ok(alias_dto(
            self.writer.create_alias(&alias, actor.user_id, key).await?,
        ))
    }

    pub async fn update_alias(
        &self,
        actor: ActorContext,
        owner_kind: NameOwnerKind,
        owner_id: uuid::Uuid,
        alias_id: AliasId,
        request: UpdateAliasRequest,
        key: &str,
    ) -> Result<AliasDto, AppError> {
        require_admin(actor.role)?;
        let mut alias = self
            .catalog
            .alias(actor.tenant_id, alias_id)
            .await?
            .ok_or_else(|| DomainError::not_found("别名不存在或不属于当前租户"))?;
        if alias.owner_kind != owner_kind || alias.owner_id != owner_id {
            return Err(DomainError::validation("别名不属于该资料").into());
        }
        alias.update(request.name, request.active, request.sort_order)?;
        Ok(alias_dto(
            self.writer.update_alias(&alias, actor.user_id, key).await?,
        ))
    }

    pub async fn delete_alias(
        &self,
        actor: ActorContext,
        owner_kind: NameOwnerKind,
        owner_id: uuid::Uuid,
        alias_id: AliasId,
        key: &str,
    ) -> Result<(), AppError> {
        require_admin(actor.role)?;
        let alias = self
            .catalog
            .alias(actor.tenant_id, alias_id)
            .await?
            .ok_or_else(|| DomainError::not_found("别名不存在或不属于当前租户"))?;
        if alias.owner_kind != owner_kind || alias.owner_id != owner_id {
            return Err(DomainError::validation("别名不属于该资料").into());
        }
        // 被当前资料选为展示别名的别名（无论手工还是历史）有业务引用，禁止物理删除
        if let Ok(Some(current_display)) = self
            .catalog
            .display_alias(actor.tenant_id, owner_kind, owner_id)
            .await
            && current_display.id == alias_id
        {
            return Err(DomainError::validation("该别名当前为展示别名，不能物理删除").into());
        }
        self.writer
            .delete_alias(actor.tenant_id, alias_id, actor.user_id, key)
            .await
    }

    pub async fn set_display_alias(
        &self,
        actor: ActorContext,
        owner_kind: NameOwnerKind,
        owner_id: uuid::Uuid,
        request: DisplayAliasRequest,
        key: &str,
    ) -> Result<Option<AliasDto>, AppError> {
        require_admin(actor.role)?;
        self.require_owner(actor.tenant_id, owner_kind, owner_id)
            .await?;
        let selected = if let Some(sort_order) = request.sort_order {
            if sort_order <= 0 {
                return Err(DomainError::validation("别名顺序号必须大于 0").into());
            }
            let alias = self
                .catalog
                .alias_by_sort_order(actor.tenant_id, owner_kind, owner_id, sort_order)
                .await?
                .ok_or_else(|| DomainError::not_found("别名顺序号不存在"))?;
            if alias.alias_type != AliasType::Name {
                return Err(DomainError::validation("编码别名不能作为对外展示名称").into());
            }
            if !alias.active {
                return Err(DomainError::validation("别名已停用，不能作为展示名称").into());
            }
            Some(alias)
        } else {
            None
        };
        self.writer
            .set_display_alias(
                actor.tenant_id,
                owner_kind,
                owner_id,
                selected.as_ref().map(|alias| alias.id),
                key,
            )
            .await?;
        Ok(selected.map(alias_dto))
    }

    pub async fn list_product_partner_links(
        &self,
        actor: ActorContext,
        product_id: Option<ProductId>,
        partner_id: Option<PartnerId>,
        role: Option<PartnerRole>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Page<ProductPartnerLinkDto>, AppError> {
        let page = self
            .catalog
            .product_partner_links(
                actor.tenant_id,
                product_id,
                partner_id,
                role,
                pagination(limit, offset)?,
            )
            .await?;
        Ok(Page {
            items: page
                .items
                .into_iter()
                .map(product_partner_link_dto)
                .collect(),
            total: page.total,
        })
    }

    pub async fn create_product_partner_link(
        &self,
        actor: ActorContext,
        request: CreateProductPartnerLinkRequest,
        key: &str,
    ) -> Result<ProductPartnerLinkDto, AppError> {
        require_admin(actor.role)?;
        let role = parse_partner_role(&request.partner_role)?;
        let product_id = request.product_id.into();
        let partner_id = request.partner_id.map(Into::into);
        self.validate_link(actor.tenant_id, product_id, partner_id, role)
            .await?;
        let mut link = ProductPartnerLink::new(
            actor.tenant_id,
            product_id,
            partner_id,
            role,
            request.product_name,
            request.product_code,
        )?;
        // 旧商品已绑定物料时自动回填 goods_id（同物料其他旧商品可聚合查询）
        self.bridge_goods_id_for_product(actor.tenant_id, product_id, |gid| {
            link.goods_id = Some(gid);
        })
        .await?;
        Ok(product_partner_link_dto(
            ProductPartnerLinkWritePort::create(self.writer.as_ref(), &link, actor.user_id, key)
                .await?,
        ))
    }

    pub async fn update_product_partner_link(
        &self,
        actor: ActorContext,
        id: ProductPartnerLinkId,
        request: UpdateProductPartnerLinkRequest,
        key: &str,
    ) -> Result<ProductPartnerLinkDto, AppError> {
        require_admin(actor.role)?;
        let role = parse_partner_role(&request.partner_role)?;
        let product_id = request.product_id.into();
        let partner_id = request.partner_id.map(Into::into);
        let mut link = self
            .catalog
            .product_partner_link(actor.tenant_id, id)
            .await?
            .ok_or_else(|| DomainError::not_found("商品关系不存在或不属于当前租户"))?;
        if link.partner_id != partner_id || link.partner_role != role {
            return Err(DomainError::validation("往来单位与角色创建后不可变更").into());
        }
        // 按物料聚合时可能展示同物料其他旧商品的关系；编辑仍写记录自身的 product_id。
        if link.product_id != product_id {
            return Err(DomainError::validation("商品关系归属与请求不一致").into());
        }
        if request.active {
            self.validate_link(actor.tenant_id, link.product_id, partner_id, role)
                .await?;
        }
        link.update(request.product_name, request.product_code, request.active)?;
        Ok(product_partner_link_dto(
            ProductPartnerLinkWritePort::update(self.writer.as_ref(), &link, actor.user_id, key)
                .await?,
        ))
    }

    /// 物理删除商品往来单位关系（别名）。仅管理员可操作，删除后不可恢复。
    pub async fn delete_product_partner_link(
        &self,
        actor: ActorContext,
        id: ProductPartnerLinkId,
        key: &str,
    ) -> Result<(), AppError> {
        require_admin(actor.role)?;
        ProductPartnerLinkWritePort::delete(
            self.writer.as_ref(),
            actor.tenant_id,
            id,
            actor.user_id,
            key,
        )
        .await
    }

    async fn require_product(
        &self,
        tenant_id: jxc_domain::TenantId,
        id: ProductId,
    ) -> Result<Product, AppError> {
        self.products
            .find(tenant_id, id)
            .await?
            .ok_or_else(|| DomainError::not_found("商品不存在或不属于当前租户").into())
    }

    async fn validate_link(
        &self,
        tenant_id: jxc_domain::TenantId,
        product_id: ProductId,
        partner_id: Option<PartnerId>,
        role: PartnerRole,
    ) -> Result<(), AppError> {
        let product = self.require_product(tenant_id, product_id).await?;
        if !product.active {
            return Err(DomainError::validation("商品已停用").into());
        }
        // 未指定具体往来单位时表示对整个角色生效，无需校验单位
        let Some(partner_id) = partner_id else {
            return Ok(());
        };
        let partner = self
            .partners
            .find(tenant_id, partner_id)
            .await?
            .ok_or_else(|| DomainError::not_found("往来单位不存在或不属于当前租户"))?;
        if !partner.active || !partner.has_role(role) {
            return Err(DomainError::validation("往来单位已停用或角色不匹配").into());
        }
        Ok(())
    }

    /// 旧商品→新物料桥接：查询绑定 goods_id，若存在则执行 `f` 写入实体。
    /// 商品未绑定或 goods 仓储未注入时静默跳过（不阻断旧路径）。
    async fn bridge_goods_id_for_product<F>(
        &self,
        tenant_id: jxc_domain::TenantId,
        product_id: jxc_domain::ProductId,
        mut f: F,
    ) -> Result<(), AppError>
    where
        F: FnMut(jxc_domain::GoodsId) + Send,
    {
        if let Some(goods_repo) = &self.goods
            && let Some(binding) = self
                .catalog
                .product_sku_binding(tenant_id, product_id)
                .await?
            && let Some(sku) = goods_repo.find_sku(tenant_id, binding.sku_id).await?
        {
            f(sku.goods_id);
        }
        Ok(())
    }

    /// 旧商品→新 SKU 桥接：查询绑定 sku_id，若存在则执行 `f` 写入实体。
    async fn bridge_sku_id_for_product<F>(
        &self,
        tenant_id: jxc_domain::TenantId,
        product_id: jxc_domain::ProductId,
        mut f: F,
    ) -> Result<(), AppError>
    where
        F: FnMut(jxc_domain::SkuId) + Send,
    {
        if let Some(binding) = self
            .catalog
            .product_sku_binding(tenant_id, product_id)
            .await?
        {
            f(binding.sku_id);
        }
        Ok(())
    }

    async fn require_owner(
        &self,
        tenant_id: jxc_domain::TenantId,
        kind: NameOwnerKind,
        owner_id: uuid::Uuid,
    ) -> Result<(), AppError> {
        let exists = match kind {
            NameOwnerKind::Product => self
                .products
                .find(tenant_id, owner_id.into())
                .await?
                .is_some(),
            NameOwnerKind::Partner => self
                .partners
                .find(tenant_id, owner_id.into())
                .await?
                .is_some(),
            NameOwnerKind::Warehouse => self
                .warehouses
                .find(tenant_id, owner_id.into())
                .await?
                .is_some(),
        };
        if exists {
            Ok(())
        } else {
            Err(DomainError::not_found("资料不存在或不属于当前租户").into())
        }
    }
}

fn parse_category_kind(value: &str) -> Result<CategoryKind, AppError> {
    match value {
        "product" => Ok(CategoryKind::Product),
        "partner" => Ok(CategoryKind::Partner),
        "warehouse" => Ok(CategoryKind::Warehouse),
        _ => Err(DomainError::validation("分类类型必须是 product、partner 或 warehouse").into()),
    }
}

fn parse_partner_role(value: &str) -> Result<PartnerRole, AppError> {
    match value {
        "supplier" => Ok(PartnerRole::Supplier),
        "customer" => Ok(PartnerRole::Customer),
        _ => Err(DomainError::validation("往来单位角色必须是 supplier 或 customer").into()),
    }
}

fn category_dto(category: Category) -> CategoryDto {
    CategoryDto {
        id: category.id.as_uuid(),
        kind: category.kind.as_str().into(),
        parent_id: category.parent_id.map(|id| id.as_uuid()),
        code: category.code,
        name: category.name,
        sort_order: category.sort_order,
        active: category.active,
        created_at: category.created_at,
        updated_at: category.updated_at,
    }
}

fn product_barcode_dto(barcode: ProductBarcode) -> ProductBarcodeDto {
    ProductBarcodeDto {
        id: barcode.id.as_uuid(),
        product_id: barcode.product_id.as_uuid(),
        sku_id: barcode.sku_id.map(|id| id.as_uuid()),
        code_type: barcode.code_type.as_str().into(),
        code_value: barcode.code_value,
        is_primary: barcode.is_primary,
        active: barcode.active,
        valid_from: barcode.valid_from,
        valid_to: barcode.valid_to,
        created_at: barcode.created_at,
        updated_at: barcode.updated_at,
    }
}

fn normalize_barcode_lookup(value: &str) -> Result<String, AppError> {
    let normalized: String = value
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .flat_map(|ch| ch.to_uppercase())
        .collect();
    if normalized.is_empty()
        || normalized.len() > 64
        || !normalized
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(DomainError::validation("条码格式不正确").into());
    }
    Ok(normalized)
}

fn product_unit_dto(unit: ProductUnit) -> ProductUnitDto {
    ProductUnitDto {
        id: unit.id.as_uuid(),
        product_id: unit.product_id.as_uuid(),
        name: unit.name,
        factor_to_base: unit.factor_to_base,
        is_base: unit.is_base,
        active: unit.active,
        created_at: unit.created_at,
        updated_at: unit.updated_at,
    }
}

fn alias_dto(alias: Alias) -> AliasDto {
    AliasDto {
        id: alias.id.as_uuid(),
        owner_kind: alias.owner_kind.as_str().into(),
        owner_id: alias.owner_id,
        goods_id: alias.goods_id.map(|id| id.as_uuid()),
        alias_type: alias.alias_type.as_str().into(),
        name: alias.name,
        sort_order: alias.sort_order,
        source: alias.source.as_str().into(),
        active: alias.active,
        historical_changed_at: alias.historical_changed_at,
        changed_by: alias.changed_by.map(|id| id.as_uuid()),
        reason: alias.reason,
        created_at: alias.created_at,
        updated_at: alias.updated_at,
    }
}

fn product_partner_link_dto(link: ProductPartnerLink) -> ProductPartnerLinkDto {
    ProductPartnerLinkDto {
        id: link.id.as_uuid(),
        product_id: link.product_id.as_uuid(),
        goods_id: link.goods_id.map(|id| id.as_uuid()),
        partner_id: link.partner_id.map(|id| id.as_uuid()),
        partner_role: link.partner_role.as_str().into(),
        product_name: link.product_name,
        product_code: link.product_code,
        active: link.active,
        created_at: link.created_at,
        updated_at: link.updated_at,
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

fn parse_partner_roles(
    values: &[String],
) -> Result<std::collections::BTreeSet<jxc_domain::PartnerRole>, AppError> {
    values
        .iter()
        .map(|value| match value.as_str() {
            "customer" => Ok(jxc_domain::PartnerRole::Customer),
            "supplier" => Ok(jxc_domain::PartnerRole::Supplier),
            _ => Err(AppError::from(jxc_domain::DomainError::validation(
                "roles 只能包含 customer 或 supplier",
            ))),
        })
        .collect()
}

impl MasterDataService {
    /// 查询当前租户的 SKU 序列状态（用于 admin 界面的用尽预警）。
    pub async fn sku_status(
        &self,
        tenant_id: jxc_domain::TenantId,
    ) -> Result<SkuSequenceStatus, AppError> {
        Ok(self.sku_gen.status(tenant_id).await?)
    }

    async fn validate_category(
        &self,
        tenant_id: jxc_domain::TenantId,
        kind: CategoryKind,
        category_id: Option<CategoryId>,
    ) -> Result<(), AppError> {
        if let Some(category_id) = category_id {
            let category = self
                .catalog
                .category(tenant_id, category_id)
                .await?
                .ok_or_else(|| DomainError::validation("分类不存在或不属于当前租户"))?;
            if category.kind != kind || !category.active {
                return Err(DomainError::validation("分类类型不匹配或已停用").into());
            }
        }
        Ok(())
    }
}

fn normalize_image_url(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn apply_shared_goods_to_product_dto(dto: &mut ProductDto, shared: &OldProductGoodsSummary) {
    dto.name = shared.name.clone();
    // display_name 可能来自独立选择的别名；没有别名时才跟随物料主名称。
    if dto.display_alias_id.is_none() {
        dto.display_name = shared.name.clone();
    }
    dto.specification = shared.spec_base.clone();
    dto.unit = shared.base_unit_name.clone();
    dto.category_id = shared.category_id.map(|id| id.as_uuid());
    dto.active = shared.active;
}

pub(crate) fn product_dto(product: Product, display: Option<Alias>) -> ProductDto {
    ProductDto {
        id: product.id.as_uuid(),
        sku: product.sku,
        name: product.name.clone(),
        display_name: display
            .as_ref()
            .map_or_else(|| product.name.clone(), |alias| alias.name.clone()),
        display_alias_id: display.as_ref().map(|alias| alias.id.as_uuid()),
        display_alias_sort_order: display.map(|alias| alias.sort_order),
        specification: product.specification,
        image_url: product.image_url,
        unit: product.unit,
        base_unit_id: product.base_unit_id.as_uuid(),
        category_id: product.category_id.map(|id| id.as_uuid()),
        attributes: product.attributes,
        active: product.active,
        created_at: product.created_at,
        updated_at: product.updated_at,
    }
}

fn warehouse_dto(warehouse: Warehouse, display: Option<Alias>) -> WarehouseDto {
    WarehouseDto {
        id: warehouse.id.as_uuid(),
        code: warehouse.code,
        name: warehouse.name.clone(),
        display_name: display
            .as_ref()
            .map_or_else(|| warehouse.name.clone(), |alias| alias.name.clone()),
        display_alias_id: display.as_ref().map(|alias| alias.id.as_uuid()),
        display_alias_sort_order: display.map(|alias| alias.sort_order),
        address: warehouse.address,
        category_id: warehouse.category_id.map(|id| id.as_uuid()),
        attributes: warehouse.attributes,
        active: warehouse.active,
        created_at: warehouse.created_at,
        updated_at: warehouse.updated_at,
    }
}

fn partner_dto(partner: Partner, display: Option<Alias>) -> PartnerDto {
    let display_name = display
        .as_ref()
        .map_or_else(|| partner.name.clone(), |alias| alias.name.clone());
    let display_alias_id = display.as_ref().map(|alias| alias.id.as_uuid());
    let display_alias_sort_order = display.map(|alias| alias.sort_order);
    PartnerDto {
        id: partner.id.as_uuid(),
        kind: partner.kind.as_str().into(),
        roles: partner
            .roles
            .iter()
            .map(|role| role.as_str().to_string())
            .collect(),
        category_id: partner.category_id.map(|id| id.as_uuid()),
        attributes: partner.attributes,
        code: partner.code,
        name: partner.name,
        display_name,
        display_alias_id,
        display_alias_sort_order,
        contact_name: partner.contact_name,
        phone: partner.phone,
        active: partner.active,
        created_at: partner.created_at,
        updated_at: partner.updated_at,
    }
}
