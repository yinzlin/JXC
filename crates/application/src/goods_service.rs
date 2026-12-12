use std::sync::Arc;

use jxc_contracts::{
    BindProductSkuRequest, CreateGoodsRequest, CreateSkuRequest, CreateUnitRequest,
    EnsureDefaultProductSkuRequest, GoodsDto, GoodsFlagsDto, ProductSkuBindingDto, SkuDto, UnitDto,
};
use jxc_domain::{GoodsRepository, UnitRepository, *};

use crate::{ActorContext, AppError};

pub struct GoodsService {
    goods: Arc<dyn GoodsRepository>,
    units: Arc<dyn UnitRepository>,
}

impl GoodsService {
    pub fn new(goods: Arc<dyn GoodsRepository>, units: Arc<dyn UnitRepository>) -> Self {
        Self { goods, units }
    }

    pub async fn create_goods(
        &self,
        actor: ActorContext,
        request: CreateGoodsRequest,
    ) -> Result<GoodsDto, AppError> {
        require_master_data_write(actor.role)?;
        let flags = GoodsFlags {
            has_batch: request.flags.has_batch,
            has_expire: request.flags.has_expire,
            has_serial_number: request.flags.has_serial_number,
            is_service: request.flags.is_service,
            is_bom_root: request.flags.is_bom_root,
            purchase_allowed: request.flags.purchase_allowed,
            sales_allowed: request.flags.sales_allowed,
            production_consumable: request.flags.production_consumable,
            manufactured: request.flags.manufactured,
            track_inventory: request.flags.track_inventory,
            allow_negative_stock: request.flags.allow_negative_stock,
        };
        let mut goods = Goods::new(
            actor.tenant_id,
            request.goods_code,
            request.name,
            request.spec_base,
            request.base_unit_name,
            request.category_id.map(Into::into),
            flags,
        )?;
        goods.base_unit_id = request.base_unit_id.map(Into::into);
        self.goods.create_goods(&goods).await?;
        Ok(goods_dto(&goods))
    }

    pub async fn get_goods(&self, actor: ActorContext, id: GoodsId) -> Result<GoodsDto, AppError> {
        self.goods
            .find_goods(actor.tenant_id, id)
            .await?
            .map(|goods| goods_dto(&goods))
            .ok_or_else(|| AppError::from(DomainError::not_found("物料不存在")))
    }

    pub async fn create_sku(
        &self,
        actor: ActorContext,
        request: CreateSkuRequest,
    ) -> Result<SkuDto, AppError> {
        require_master_data_write(actor.role)?;
        let goods = self
            .goods
            .find_goods(actor.tenant_id, request.goods_id.into())
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("物料不存在")))?;
        let rate = request.conversion_rate.parse::<Rate6>()?;
        let mut sku = Sku::new(
            actor.tenant_id,
            goods.id,
            request.sku_code,
            request.unit_name,
            rate,
            request.package_spec,
            request.barcode,
        )?;
        sku.unit_id = request.unit_id.map(Into::into);
        self.goods.create_sku(&sku).await?;
        Ok(sku_dto(&sku))
    }

    pub async fn list_skus(
        &self,
        actor: ActorContext,
        goods_id: Option<GoodsId>,
    ) -> Result<Vec<SkuDto>, AppError> {
        Ok(self
            .goods
            .list_skus(actor.tenant_id, goods_id)
            .await?
            .into_iter()
            .map(|sku| sku_dto(&sku))
            .collect())
    }

    pub async fn list_goods(&self, actor: ActorContext) -> Result<Vec<GoodsDto>, AppError> {
        Ok(self
            .goods
            .list_goods(actor.tenant_id)
            .await?
            .iter()
            .map(|goods| {
                let mut dto = goods_dto(goods);
                // 列表不返回可能为数 MB 的 data URL；详情接口保留图片。
                dto.image_url = None;
                dto
            })
            .collect())
    }

    pub async fn create_unit(
        &self,
        actor: ActorContext,
        request: CreateUnitRequest,
    ) -> Result<UnitDto, AppError> {
        require_master_data_write(actor.role)?;
        let unit = Unit {
            id: UnitId::new(),
            tenant_id: actor.tenant_id,
            code: request.code,
            name: request.name.trim().to_string(),
            active: true,
        };
        self.units.create(&unit).await?;
        Ok(unit_dto(&unit))
    }

    pub async fn list_units(&self, actor: ActorContext) -> Result<Vec<UnitDto>, AppError> {
        Ok(self
            .units
            .list(actor.tenant_id)
            .await?
            .into_iter()
            .map(|unit| unit_dto(&unit))
            .collect())
    }

    pub async fn bind_product_sku(
        &self,
        actor: ActorContext,
        request: BindProductSkuRequest,
    ) -> Result<ProductSkuBindingDto, AppError> {
        require_master_data_write(actor.role)?;
        let binding = self
            .goods
            .bind_product_sku(
                actor.tenant_id,
                request.product_id.into(),
                request.sku_id.into(),
                chrono::Utc::now(),
            )
            .await?;
        Ok(binding_dto(binding))
    }

    pub async fn ensure_default_product_sku(
        &self,
        actor: ActorContext,
        request: EnsureDefaultProductSkuRequest,
    ) -> Result<ProductSkuBindingDto, AppError> {
        require_master_data_write(actor.role)?;
        let binding = self
            .goods
            .ensure_default_product_sku(
                actor.tenant_id,
                request.product_id.into(),
                chrono::Utc::now(),
            )
            .await?;
        Ok(binding_dto(binding))
    }

    pub async fn list_product_sku_bindings(
        &self,
        actor: ActorContext,
    ) -> Result<Vec<ProductSkuBindingDto>, AppError> {
        Ok(self
            .goods
            .list_product_sku_bindings(actor.tenant_id)
            .await?
            .into_iter()
            .map(binding_dto)
            .collect())
    }
}

fn require_master_data_write(role: Role) -> Result<(), AppError> {
    if role.can_manage_purchase() || role.can_manage_sales() || role.can_manage_inventory() {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

fn goods_dto(goods: &Goods) -> GoodsDto {
    GoodsDto {
        id: goods.id.as_uuid(),
        goods_code: goods.goods_code.clone(),
        name: goods.name.clone(),
        spec_base: goods.spec_base.clone(),
        image_url: goods.image_url.clone(),
        base_unit_id: goods.base_unit_id.map(|id| id.as_uuid()),
        base_unit_name: goods.base_unit_name.clone(),
        category_id: goods.category_id.map(|id| id.as_uuid()),
        flags: GoodsFlagsDto {
            has_batch: goods.flags.has_batch,
            has_expire: goods.flags.has_expire,
            has_serial_number: goods.flags.has_serial_number,
            is_service: goods.flags.is_service,
            is_bom_root: goods.flags.is_bom_root,
            purchase_allowed: goods.flags.purchase_allowed,
            sales_allowed: goods.flags.sales_allowed,
            production_consumable: goods.flags.production_consumable,
            manufactured: goods.flags.manufactured,
            track_inventory: goods.flags.track_inventory,
            allow_negative_stock: goods.flags.allow_negative_stock,
        },
        active: goods.active,
    }
}

fn sku_dto(sku: &Sku) -> SkuDto {
    SkuDto {
        id: sku.id.as_uuid(),
        goods_id: sku.goods_id.as_uuid(),
        sku_code: sku.sku_code.clone(),
        unit_id: sku.unit_id.map(|id| id.as_uuid()),
        unit_name: sku.unit_name.clone(),
        conversion_rate: sku.conversion_rate.to_string(),
        package_spec: sku.package_spec.clone(),
        barcode: sku.barcode.clone(),
        active: sku.active,
    }
}

fn unit_dto(unit: &Unit) -> UnitDto {
    UnitDto {
        id: unit.id.as_uuid(),
        code: unit.code.clone(),
        name: unit.name.clone(),
        active: unit.active,
    }
}

fn binding_dto(binding: ProductSkuBinding) -> ProductSkuBindingDto {
    ProductSkuBindingDto {
        product_id: binding.product_id.as_uuid(),
        sku_id: binding.sku_id.as_uuid(),
        created_at: binding.created_at,
    }
}
