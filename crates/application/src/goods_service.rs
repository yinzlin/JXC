use std::sync::Arc;

use jxc_contracts::{
    BindProductSkuRequest, CreateGoodsRequest, CreateGoodsWithDefaultSkuRequest, CreateSkuRequest,
    CreateUnitRequest, DeactivationImpactDto, EnsureDefaultProductSkuRequest, GoodsDto,
    GoodsFlagsDto, GoodsMergeImpactDto, GoodsMergeRequest, GoodsMergeResultDto,
    GoodsWithDefaultSkuDto, Page as ContractPage, ProductSkuBindingDto, SkuDto,
    SkuLegacyProductDto, SkuScanCandidateDto, SkuScanRequest, SkuScanResultDto, UnitDto,
    UpdateGoodsRequest, UpdateSkuRequest,
};
use jxc_domain::{GoodsRepository, UnitRepository, *};

use crate::{ActorContext, AppError};

pub struct GoodsService {
    goods: Arc<dyn GoodsRepository>,
    units: Arc<dyn UnitRepository>,
    scale: Arc<dyn ScaleRepository>,
    products: Arc<dyn ProductRepository>,
}

impl GoodsService {
    pub fn new(
        goods: Arc<dyn GoodsRepository>,
        units: Arc<dyn UnitRepository>,
        scale: Arc<dyn ScaleRepository>,
        products: Arc<dyn ProductRepository>,
    ) -> Self {
        Self {
            goods,
            units,
            scale,
            products,
        }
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
            .create_goods_idempotent(&goods, actor.user_id, idempotency_key)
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
            .create_goods_with_default_sku_idempotent(&goods, &sku, actor.user_id, idempotency_key)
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
        if goods.merged_to_goods_id.is_some() && request.active {
            return Err(AppError::validation("已合并物料不能重新启用"));
        }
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
        if request.reference_purchase_price.is_some() || request.reference_sale_price.is_some() {
            crate::require_admin(actor.role)?;
        }
        if let Some(price) = request.reference_purchase_price {
            goods.reference_purchase_price = price
                .map(|value| {
                    if value.is_sign_negative() {
                        return Err(DomainError::validation("参考进价不能为负数"));
                    }
                    Price6::from_decimal(value)
                })
                .transpose()
                .map_err(AppError::from)?;
        }
        if let Some(price) = request.reference_sale_price {
            goods.reference_sale_price = price
                .map(|value| {
                    if value.is_sign_negative() {
                        return Err(DomainError::validation("参考售价不能为负数"));
                    }
                    Price6::from_decimal(value)
                })
                .transpose()
                .map_err(AppError::from)?;
        }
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
            .update_goods_idempotent(&goods, actor.user_id, idempotency_key)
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

    pub async fn goods_merge_impact(
        &self,
        actor: ActorContext,
        source: GoodsId,
        target: GoodsId,
    ) -> Result<GoodsMergeImpactDto, AppError> {
        let impact = self
            .goods
            .goods_merge_impact(actor.tenant_id, source, target)
            .await?;
        Ok(merge_impact_dto(impact))
    }

    pub async fn merge_goods(
        &self,
        actor: ActorContext,
        source: GoodsId,
        request: GoodsMergeRequest,
        idempotency_key: &str,
    ) -> Result<GoodsMergeResultDto, AppError> {
        require_master_data_write(actor.role)?;
        let target = GoodsId::from(request.target_goods_id);
        let result = self
            .goods
            .merge_goods(
                actor.tenant_id,
                source,
                target,
                actor.user_id,
                idempotency_key,
            )
            .await?;
        if let Some(json) = result.response_json {
            return serde_json::from_str(&json)
                .map_err(|error| AppError::infrastructure(format!("幂等响应快照损坏: {error}")));
        }
        Ok(merge_result_dto(result.value))
    }

    pub async fn scan_sku(
        &self,
        actor: ActorContext,
        request: SkuScanRequest,
    ) -> Result<SkuScanResultDto, AppError> {
        let code = normalize_scan_code(&request.code)?;
        if let Some(device_id) = request.device_id {
            let device = self
                .scale
                .device(actor.tenant_id, ScaleDeviceId::from(device_id))
                .await?
                .ok_or_else(|| DomainError::not_found("电子秤设备不存在"))?;
            let parsed = device.parse_barcode(&code)?;
            let scale_code = self
                .scale
                .scale_code_by_plu(actor.tenant_id, device.id, &parsed.plu)
                .await?
                .filter(|item| item.active)
                .ok_or_else(|| DomainError::not_found("PLU 未绑定启用商品"))?;
            let product = self
                .products
                .find(actor.tenant_id, scale_code.product_id)
                .await?
                .ok_or_else(|| DomainError::not_found("PLU 关联的商品不存在"))?;
            if !product.active {
                return Err(DomainError::validation("PLU 关联的商品已停用").into());
            }
            let sku_id = scale_code.sku_id.ok_or_else(|| {
                DomainError::validation("PLU 尚未关联 SKU，请先在“商品关联”中完成绑定")
            })?;
            let sku = self.require_sku(actor.tenant_id, sku_id).await?;
            let goods = self.require_goods(actor.tenant_id, sku.goods_id).await?;
            if !sku.active || !goods.active {
                return Err(DomainError::validation("PLU 关联的物料或 SKU 已停用").into());
            }
            let lookup = SkuScanLookup {
                matches: vec![SkuScanMatch {
                    sku,
                    goods,
                    matched_by: vec!["scale_plu".to_string()],
                    product_id: Some(product.id),
                    product_code: Some(product.sku),
                }],
                unbound_products: Vec::new(),
            };
            let value = parsed.value.to_string();
            return Ok(scan_result_dto(
                code,
                lookup,
                Some((parsed.plu, parsed.value_kind.as_str().to_string(), value)),
            ));
        }
        let lookup = self.goods.scan_sku(actor.tenant_id, &code).await?;
        Ok(scan_result_dto(code, lookup, None))
    }

    pub async fn sku_legacy_product(
        &self,
        actor: ActorContext,
        sku_id: SkuId,
    ) -> Result<SkuLegacyProductDto, AppError> {
        self.require_sku(actor.tenant_id, sku_id).await?;
        let binding = self
            .goods
            .find_binding_for_sku(actor.tenant_id, sku_id)
            .await?;
        let Some(binding) = binding else {
            return Ok(SkuLegacyProductDto {
                sku_id: sku_id.as_uuid(),
                product_id: None,
                product_code: None,
                product_name: None,
                bound: false,
            });
        };
        let product = self
            .products
            .find(actor.tenant_id, binding.product_id)
            .await?;
        Ok(SkuLegacyProductDto {
            sku_id: sku_id.as_uuid(),
            product_id: Some(binding.product_id.as_uuid()),
            product_code: product.as_ref().map(|item| item.sku.clone()),
            product_name: product.map(|item| item.name),
            bound: true,
        })
    }

    pub async fn ensure_legacy_product_for_sku(
        &self,
        actor: ActorContext,
        sku_id: SkuId,
        idempotency_key: &str,
    ) -> Result<SkuLegacyProductDto, AppError> {
        require_master_data_write(actor.role)?;
        self.require_sku(actor.tenant_id, sku_id).await?;
        let binding = self
            .goods
            .ensure_legacy_product_for_sku(actor.tenant_id, sku_id, actor.user_id, idempotency_key)
            .await?;
        let product = self
            .products
            .find(actor.tenant_id, binding.product_id)
            .await?;
        Ok(SkuLegacyProductDto {
            sku_id: sku_id.as_uuid(),
            product_id: Some(binding.product_id.as_uuid()),
            product_code: product.as_ref().map(|item| item.sku.clone()),
            product_name: product.map(|item| item.name),
            bound: true,
        })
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
        if goods.merged_to_goods_id.is_some() {
            return Err(AppError::validation(
                "已合并物料仅保留审计记录，不能新增 SKU；请到合并目标物料下维护",
            ));
        }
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
            .create_sku_idempotent(&sku, actor.user_id, idempotency_key)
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
            .update_sku_idempotent(&sku, actor.user_id, idempotency_key)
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

fn normalize_scan_code(value: &str) -> Result<String, AppError> {
    let compact: String = value
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .flat_map(char::to_uppercase)
        .collect();
    // 纯数字 GTIN 允许录入空格/连字符分组；供应商编码中的连字符属于有效值。
    let normalized = if compact.chars().all(|ch| ch.is_ascii_digit() || ch == '-') {
        compact.replace('-', "")
    } else {
        compact
    };
    if normalized.is_empty() || normalized.chars().count() > 128 {
        return Err(AppError::validation("条码或编码长度必须为 1-128 个字符"));
    }
    if !normalized
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
    {
        return Err(AppError::validation("条码或编码包含不支持的字符"));
    }
    Ok(normalized)
}

#[cfg(test)]
mod scan_normalization_tests {
    use super::normalize_scan_code;

    #[test]
    fn gtin_separators_are_removed_but_supplier_code_hyphens_are_preserved() {
        assert_eq!(
            normalize_scan_code("6901 2345-6789-0").unwrap(),
            "6901234567890"
        );
        assert_eq!(normalize_scan_code(" sup-001_a ").unwrap(), "SUP-001_A");
        assert!(normalize_scan_code("bad code!").is_err());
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

pub fn goods_merge_response_json(result: &GoodsMergeResult) -> Result<String, AppError> {
    Ok(serde_json::to_string(&merge_result_dto(result.clone()))
        .map_err(|error| AppError::infrastructure(format!("序列化物料合并响应失败: {error}")))?)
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

fn merge_impact_dto(impact: GoodsMergeImpact) -> GoodsMergeImpactDto {
    let blockers = impact.blockers();
    GoodsMergeImpactDto {
        source_goods_id: impact.source.id.as_uuid(),
        target_goods_id: impact.target.id.as_uuid(),
        allowed: impact.allowed(),
        source_active: impact.source.active,
        target_active: impact.target.active,
        base_unit_compatible: impact.base_unit_compatible,
        source_sku_count: impact.source_sku_count,
        active_sku_count: impact.active_sku_count,
        stock_row_count: impact.stock_row_count,
        stock_warehouse_count: impact.stock_warehouse_count,
        external_mapping_count: impact.external_mapping_count,
        external_mapping_conflict_count: impact.external_mapping_conflict_count,
        external_mapping_conflicts: impact.external_mapping_conflicts,
        open_stock_bills: impact.deactivation.open_stock_bills,
        open_legacy_orders: impact.deactivation.open_legacy_orders,
        open_stock_bill_count: impact.deactivation.open_stock_bill_count,
        open_legacy_order_count: impact.deactivation.open_legacy_order_count,
        blockers,
        history_warning:
            "历史单据明细保留原 SKU ID，不会改写；按新物料汇总历史报表时口径会随当前归属变化。"
                .to_string(),
    }
}

fn merge_result_dto(result: GoodsMergeResult) -> GoodsMergeResultDto {
    GoodsMergeResultDto {
        source: goods_dto(&result.source),
        target: goods_dto(&result.target),
        moved_sku_count: result.moved_sku_count,
        moved_external_mapping_count: result.moved_external_mapping_count,
    }
}

fn scan_result_dto(
    code: String,
    lookup: SkuScanLookup,
    scale: Option<(String, String, String)>,
) -> SkuScanResultDto {
    let candidates = lookup
        .matches
        .into_iter()
        .map(|item| SkuScanCandidateDto {
            sku: sku_dto(&item.sku),
            goods: goods_dto(&item.goods),
            matched_by: item.matched_by,
            product_id: item.product_id.map(|id| id.as_uuid()),
            product_code: item.product_code,
        })
        .collect::<Vec<_>>();
    let (status, message) = match candidates.len() {
        1 => (
            "resolved",
            format!(
                "唯一匹配：{} · {}",
                candidates[0].goods.name, candidates[0].sku.sku_code
            ),
        ),
        0 if !lookup.unbound_products.is_empty() => (
            "unbound",
            "条码对应旧商品尚未绑定 SKU，请先在“商品关联”中绑定".to_string(),
        ),
        0 => (
            "not_found",
            "未找到匹配的启用 SKU、条码或商品编码".to_string(),
        ),
        _ => (
            "ambiguous",
            format!("命中 {} 个 SKU，请人工选择，不能自动绑定", candidates.len()),
        ),
    };
    let unbound = lookup.unbound_products.into_iter().next();
    SkuScanResultDto {
        status: status.to_string(),
        code,
        candidates,
        unbound_product_id: unbound.as_ref().map(|(id, _)| id.as_uuid()),
        unbound_product_code: unbound.map(|(_, code)| code),
        scale_plu: scale.as_ref().map(|value| value.0.clone()),
        scale_value_kind: scale.as_ref().map(|value| value.1.clone()),
        scale_value: scale.map(|value| value.2),
        message,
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
        reference_purchase_price: goods
            .reference_purchase_price
            .map(|value| value.to_decimal()),
        reference_sale_price: goods.reference_sale_price.map(|value| value.to_decimal()),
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
        merged_to_goods_id: goods.merged_to_goods_id.map(|id| id.as_uuid()),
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
