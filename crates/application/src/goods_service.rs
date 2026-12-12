use std::sync::Arc;

use jxc_contracts::{
    BindProductSkuRequest, CreateGoodsRequest, CreateGoodsWithDefaultSkuRequest, CreateSkuRequest,
    CreateUnitRequest, DeactivationImpactDto, EnsureDefaultProductSkuRequest, GoodsDto,
    GoodsFlagsDto, GoodsWithDefaultSkuDto, Page as ContractPage, ProductSkuBindingDto, SkuDto,
    UnitDto, UpdateGoodsRequest, UpdateSkuRequest,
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
        idempotency_key: &str,
    ) -> Result<GoodsDto, AppError> {
        require_master_data_write(actor.role)?;
        let goods = self.new_goods(actor.tenant_id, request).await?;
        let result = self
            .goods
            .create_goods_idempotent(&goods, idempotency_key)
            .await?;
        if let Some(json) = result.response_json {
            return serde_json::from_str(&json)
                .map_err(|error| AppError::infrastructure(format!("幂等响应快照损坏: {error}")));
        }
        Ok(goods_dto(&result.value))
    }

    pub async fn create_goods_with_default_sku(
        &self,
        actor: ActorContext,
        request: CreateGoodsWithDefaultSkuRequest,
        idempotency_key: &str,
    ) -> Result<GoodsWithDefaultSkuDto, AppError> {
        require_master_data_write(actor.role)?;
        let goods = self.new_goods(actor.tenant_id, request.goods).await?;
        let sku_code = request
            .sku_code
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| goods.goods_code.clone());
        let mut sku = Sku::new(
            actor.tenant_id,
            goods.id,
            sku_code,
            goods.base_unit_name.clone(),
            Rate6::from_raw(1_000_000),
            request.package_spec,
            request.barcode,
        )?;
        sku.unit_id = goods.base_unit_id;
        let result = self
            .goods
            .create_goods_with_default_sku_idempotent(&goods, &sku, idempotency_key)
            .await?;
        if let Some(json) = result.response_json {
            return serde_json::from_str(&json)
                .map_err(|error| AppError::infrastructure(format!("幂等响应快照损坏: {error}")));
        }
        let (goods, sku) = result.value;
        Ok(GoodsWithDefaultSkuDto {
            goods: goods_dto(&goods),
            sku: sku_dto(&sku),
        })
    }

    async fn new_goods(
        &self,
        tenant_id: TenantId,
        request: CreateGoodsRequest,
    ) -> Result<Goods, AppError> {
        let mut goods = Goods::new(
            tenant_id,
            request.goods_code,
            request.name,
            request.spec_base,
            request.base_unit_name.clone(),
            request.category_id.map(Into::into),
            flags_from_dto(request.flags),
        )?;
        let unit = self
            .resolve_unit(
                tenant_id,
                request.base_unit_id.map(Into::into),
                &request.base_unit_name,
            )
            .await?;
        goods.base_unit_id = Some(unit.id);
        goods.base_unit_name = unit.name;
        Ok(goods)
    }

    async fn require_unit(&self, tenant_id: TenantId, id: UnitId) -> Result<Unit, AppError> {
        self.units
            .find(tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::validation("所选单位不存在")))
    }

    async fn resolve_unit(
        &self,
        tenant_id: TenantId,
        unit_id: Option<UnitId>,
        unit_name: &str,
    ) -> Result<Unit, AppError> {
        let requested_name = unit_name.trim();
        if let Some(unit_id) = unit_id {
            let unit = self.require_unit(tenant_id, unit_id).await?;
            if requested_name.is_empty() || requested_name == unit.name {
                return Ok(unit);
            }
        }
        if requested_name.is_empty() {
            return Err(AppError::validation("单位名称不能为空"));
        }
        if let Some(unit) = self
            .units
            .list(tenant_id)
            .await?
            .into_iter()
            .find(|unit| unit.active && unit.name == requested_name)
        {
            return Ok(unit);
        }
        let unit = Unit {
            id: UnitId::new(),
            tenant_id,
            code: None,
            name: requested_name.to_string(),
            active: true,
        };
        match self.units.create(&unit).await {
            Ok(()) => Ok(unit),
            Err(DomainError::Conflict(_)) => self
                .units
                .list(tenant_id)
                .await?
                .into_iter()
                .find(|unit| unit.name == requested_name)
                .ok_or_else(|| AppError::conflict("单位创建发生冲突，请重试")),
            Err(error) => Err(AppError::from(error)),
        }
    }

    pub async fn get_goods(&self, actor: ActorContext, id: GoodsId) -> Result<GoodsDto, AppError> {
        self.goods
            .find_goods(actor.tenant_id, id)
            .await?
            .map(|goods| goods_dto(&goods))
            .ok_or_else(|| AppError::from(DomainError::not_found("物料不存在")))
    }

    pub async fn update_goods(
        &self,
        actor: ActorContext,
        id: GoodsId,
        request: UpdateGoodsRequest,
        idempotency_key: &str,
    ) -> Result<GoodsDto, AppError> {
        require_master_data_write(actor.role)?;
        let mut goods = self.require_goods(actor.tenant_id, id).await?;
        let requested_unit_name = if request.base_unit_name.trim().is_empty() {
            goods.base_unit_name.clone()
        } else {
            request.base_unit_name.clone()
        };
        let requested_unit_id = request
            .base_unit_id
            .or(goods.base_unit_id.map(|id| id.as_uuid()));
        goods.name = request.name;
        goods.spec_base = request.spec_base;
        goods.image_url = request.image_url;
        goods.category_id = request.category_id.map(Into::into);
        goods.flags = flags_from_dto(request.flags);
        goods.active = request.active;
        let unit = self
            .resolve_unit(
                actor.tenant_id,
                requested_unit_id.map(Into::into),
                &requested_unit_name,
            )
            .await?;
        goods.base_unit_id = Some(unit.id);
        goods.base_unit_name = unit.name;
        goods.updated_at = chrono::Utc::now();
        let result = self
            .goods
            .update_goods_idempotent(&goods, idempotency_key)
            .await?;
        if let Some(json) = result.response_json {
            return serde_json::from_str(&json)
                .map_err(|error| AppError::infrastructure(format!("幂等响应快照损坏: {error}")));
        }
        Ok(goods_dto(&result.value))
    }

    pub async fn deactivation_impact(
        &self,
        actor: ActorContext,
        target: DeactivationTarget,
    ) -> Result<DeactivationImpactDto, AppError> {
        match target {
            DeactivationTarget::Goods(id) => {
                self.require_goods(actor.tenant_id, id).await?;
            }
            DeactivationTarget::Sku(id) => {
                self.require_sku(actor.tenant_id, id).await?;
            }
        }
        let impact = self
            .goods
            .deactivation_impact(actor.tenant_id, target)
            .await?;
        Ok(impact_dto(impact))
    }

    async fn require_goods(&self, tenant_id: TenantId, id: GoodsId) -> Result<Goods, AppError> {
        self.goods
            .find_goods(tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("物料不存在")))
    }

    async fn require_sku(&self, tenant_id: TenantId, id: SkuId) -> Result<Sku, AppError> {
        self.goods
            .find_sku(tenant_id, id)
            .await?
            .ok_or_else(|| AppError::from(DomainError::not_found("SKU 不存在")))
    }

    pub async fn create_sku(
        &self,
        actor: ActorContext,
        request: CreateSkuRequest,
        idempotency_key: &str,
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
            request.unit_name.clone(),
            rate,
            request.package_spec,
            request.barcode,
        )?;
        let unit = self
            .resolve_unit(
                actor.tenant_id,
                request.unit_id.map(Into::into),
                &request.unit_name,
            )
            .await?;
        sku.unit_id = Some(unit.id);
        sku.unit_name = unit.name;
        let result = self
            .goods
            .create_sku_idempotent(&sku, idempotency_key)
            .await?;
        if let Some(json) = result.response_json {
            return serde_json::from_str(&json)
                .map_err(|error| AppError::infrastructure(format!("幂等响应快照损坏: {error}")));
        }
        Ok(sku_dto(&result.value))
    }

    pub async fn get_sku(&self, actor: ActorContext, id: SkuId) -> Result<SkuDto, AppError> {
        self.require_sku(actor.tenant_id, id)
            .await
            .map(|sku| sku_dto(&sku))
    }

    pub async fn update_sku(
        &self,
        actor: ActorContext,
        id: SkuId,
        request: UpdateSkuRequest,
        idempotency_key: &str,
    ) -> Result<SkuDto, AppError> {
        require_master_data_write(actor.role)?;
        let mut sku = self.require_sku(actor.tenant_id, id).await?;
        let requested_unit_name = if request.unit_name.trim().is_empty() {
            self.require_goods(actor.tenant_id, sku.goods_id)
                .await?
                .base_unit_name
        } else {
            request.unit_name.clone()
        };
        let requested_unit_id = request.unit_id.or(sku.unit_id.map(|id| id.as_uuid()));
        let unit = self
            .resolve_unit(
                actor.tenant_id,
                requested_unit_id.map(Into::into),
                &requested_unit_name,
            )
            .await?;
        sku.unit_id = Some(unit.id);
        sku.unit_name = unit.name;
        sku.conversion_rate = request.conversion_rate.parse()?;
        sku.package_spec = request.package_spec;
        sku.barcode = request.barcode;
        sku.active = request.active;
        sku.updated_at = chrono::Utc::now();
        let result = self
            .goods
            .update_sku_idempotent(&sku, idempotency_key)
            .await?;
        if let Some(json) = result.response_json {
            return serde_json::from_str(&json)
                .map_err(|error| AppError::infrastructure(format!("幂等响应快照损坏: {error}")));
        }
        Ok(sku_dto(&result.value))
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

    pub async fn search_goods(
        &self,
        actor: ActorContext,
        keyword: Option<String>,
        active: Option<bool>,
        limit: i64,
        offset: i64,
    ) -> Result<ContractPage<GoodsDto>, AppError> {
        if !(1..=200).contains(&limit) || offset < 0 {
            return Err(AppError::validation(
                "limit 必须在 1-200 之间，offset 不能小于 0",
            ));
        }
        let (items, total) = self
            .goods
            .search_goods(
                actor.tenant_id,
                keyword.as_deref().unwrap_or("").trim(),
                active,
                limit,
                offset,
            )
            .await?;
        let items = items
            .iter()
            .map(|goods| {
                let mut dto = goods_dto(goods);
                dto.image_url = None;
                dto
            })
            .collect();
        Ok(ContractPage::new(items, total, limit, offset))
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

pub fn goods_response_json(goods: &Goods) -> Result<String, AppError> {
    Ok(serde_json::to_string(&goods_dto(goods))
        .map_err(|error| AppError::infrastructure(format!("序列化物料响应失败: {error}")))?)
}

pub fn sku_response_json(sku: &Sku) -> Result<String, AppError> {
    Ok(serde_json::to_string(&sku_dto(sku))
        .map_err(|error| AppError::infrastructure(format!("序列化 SKU 响应失败: {error}")))?)
}

pub fn goods_with_sku_response_json(goods: &Goods, sku: &Sku) -> Result<String, AppError> {
    Ok(serde_json::to_string(&GoodsWithDefaultSkuDto {
        goods: goods_dto(goods),
        sku: sku_dto(sku),
    })
    .map_err(|error| AppError::infrastructure(format!("序列化物料/SKU 响应失败: {error}")))?)
}

fn flags_from_dto(flags: GoodsFlagsDto) -> GoodsFlags {
    GoodsFlags {
        has_batch: flags.has_batch,
        has_expire: flags.has_expire,
        has_serial_number: flags.has_serial_number,
        is_service: flags.is_service,
        is_bom_root: flags.is_bom_root,
        purchase_allowed: flags.purchase_allowed,
        sales_allowed: flags.sales_allowed,
        production_consumable: flags.production_consumable,
        manufactured: flags.manufactured,
        track_inventory: flags.track_inventory,
        allow_negative_stock: flags.allow_negative_stock,
    }
}

fn impact_dto(impact: DeactivationImpact) -> DeactivationImpactDto {
    DeactivationImpactDto {
        blocked: impact.blocked(),
        message: impact.message(),
        open_stock_bills: impact.open_stock_bills,
        open_legacy_orders: impact.open_legacy_orders,
        bound_product_ids: impact
            .bound_product_ids
            .into_iter()
            .map(|id| id.as_uuid())
            .collect(),
        open_stock_bill_count: impact.open_stock_bill_count,
        open_legacy_order_count: impact.open_legacy_order_count,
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
