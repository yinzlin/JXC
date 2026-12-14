use std::sync::Arc;

use jxc_contracts::*;
use jxc_domain::{
    CatalogRepository, DomainError, Goods, GoodsRepository, NameOwnerKind, ProductRepository,
    ProductScaleCode, ProductSkuBinding, ScaleDevice, ScaleDeviceId, ScaleRepository, ScaleRule,
    ScaleValueKind, Sku, SkuId, TenantId, WarehouseRepository,
};
use sha2::{Digest, Sha256};

use crate::{ActorContext, AppError, ScaleWritePort, master_data::product_dto, require_admin};

pub struct ScaleService {
    scale: Arc<dyn ScaleRepository>,
    writer: Arc<dyn ScaleWritePort>,
    products: Arc<dyn ProductRepository>,
    goods: Arc<dyn GoodsRepository>,
    warehouses: Arc<dyn WarehouseRepository>,
    catalog: Arc<dyn CatalogRepository>,
}

impl ScaleService {
    pub fn new(
        scale: Arc<dyn ScaleRepository>,
        writer: Arc<dyn ScaleWritePort>,
        products: Arc<dyn ProductRepository>,
        goods: Arc<dyn GoodsRepository>,
        warehouses: Arc<dyn WarehouseRepository>,
        catalog: Arc<dyn CatalogRepository>,
    ) -> Self {
        Self {
            scale,
            writer,
            products,
            goods,
            warehouses,
            catalog,
        }
    }

    pub async fn list_devices(&self, actor: ActorContext) -> Result<Vec<ScaleDeviceDto>, AppError> {
        require_admin(actor.role)?;
        let mut result = Vec::new();
        for device in self.scale.devices(actor.tenant_id).await? {
            result.push(self.device_dto(device).await?);
        }
        Ok(result)
    }

    pub async fn create_device(
        &self,
        actor: ActorContext,
        request: CreateScaleDeviceRequest,
        key: &str,
    ) -> Result<ScaleDeviceDto, AppError> {
        require_admin(actor.role)?;
        let warehouse_id = match request.warehouse_id {
            Some(id) => {
                let id = jxc_domain::WarehouseId::from(id);
                self.warehouses
                    .find(actor.tenant_id, id)
                    .await?
                    .ok_or_else(|| DomainError::not_found("仓库不存在或不属于当前租户"))?;
                Some(id)
            }
            None => None,
        };
        let device = ScaleDevice::new(
            actor.tenant_id,
            warehouse_id,
            request.code,
            request.name,
            ScaleRule {
                prefix: request.barcode_prefix,
                plu_length: request.plu_length,
                value_kind: ScaleValueKind::parse(&request.value_kind)?,
                value_digits: request.value_digits,
                value_decimal_places: request.value_decimal_places,
                check_digit: request.check_digit,
            },
        )?;
        self.device_dto(ScaleWritePort::create_device(self.writer.as_ref(), &device, key).await?)
            .await
    }

    pub async fn update_device(
        &self,
        actor: ActorContext,
        device_id: ScaleDeviceId,
        request: UpdateScaleDeviceRequest,
        key: &str,
    ) -> Result<ScaleDeviceDto, AppError> {
        require_admin(actor.role)?;
        let mut device = self
            .scale
            .device(actor.tenant_id, device_id)
            .await?
            .ok_or_else(|| DomainError::not_found("电子秤设备不存在"))?;
        let warehouse_id = match request.warehouse_id {
            Some(id) => {
                let id = jxc_domain::WarehouseId::from(id);
                self.warehouses
                    .find(actor.tenant_id, id)
                    .await?
                    .ok_or_else(|| DomainError::not_found("仓库不存在或不属于当前租户"))?;
                Some(id)
            }
            None => None,
        };
        device.update(
            warehouse_id,
            request.code,
            request.name,
            ScaleRule {
                prefix: request.barcode_prefix,
                plu_length: request.plu_length,
                value_kind: ScaleValueKind::parse(&request.value_kind)?,
                value_digits: request.value_digits,
                value_decimal_places: request.value_decimal_places,
                check_digit: request.check_digit,
            },
            request.active,
        )?;
        self.device_dto(ScaleWritePort::update_device(self.writer.as_ref(), &device, key).await?)
            .await
    }

    pub async fn delete_device(
        &self,
        actor: ActorContext,
        device_id: ScaleDeviceId,
        key: &str,
    ) -> Result<(), AppError> {
        require_admin(actor.role)?;
        ScaleWritePort::delete_device(self.writer.as_ref(), actor.tenant_id, device_id, key).await
    }

    pub async fn list_product_scale_codes(
        &self,
        actor: ActorContext,
        product_id: jxc_domain::ProductId,
    ) -> Result<Vec<ProductScaleCodeDto>, AppError> {
        require_admin(actor.role)?;
        self.products
            .find(actor.tenant_id, product_id)
            .await?
            .ok_or_else(|| DomainError::not_found("商品不存在或不属于当前租户"))?;
        if let Some(binding) = self
            .goods
            .find_binding_for_product(actor.tenant_id, product_id)
            .await?
        {
            return self.list_sku_scale_codes(actor, binding.sku_id).await;
        }
        let mut result = Vec::new();
        for code in self
            .scale
            .product_scale_codes(actor.tenant_id, product_id)
            .await?
        {
            let device = self
                .scale
                .device(actor.tenant_id, code.scale_device_id)
                .await?
                .ok_or_else(|| DomainError::not_found("电子秤设备不存在"))?;
            result.push(scale_code_dto(code, &device));
        }
        Ok(result)
    }

    pub async fn create_product_scale_code(
        &self,
        actor: ActorContext,
        product_id: jxc_domain::ProductId,
        request: CreateProductScaleCodeRequest,
        key: &str,
    ) -> Result<ProductScaleCodeDto, AppError> {
        require_admin(actor.role)?;
        let product = self
            .products
            .find(actor.tenant_id, product_id)
            .await?
            .ok_or_else(|| DomainError::not_found("商品不存在或不属于当前租户"))?;
        if let Some(binding) = self
            .goods
            .find_binding_for_product(actor.tenant_id, product_id)
            .await?
        {
            return self
                .create_sku_scale_code(actor, binding.sku_id, request, key)
                .await;
        }
        if !product.active {
            return Err(DomainError::validation("商品已停用").into());
        }
        let device = self
            .scale
            .device(
                actor.tenant_id,
                ScaleDeviceId::from(request.scale_device_id),
            )
            .await?
            .ok_or_else(|| DomainError::not_found("电子秤设备不存在"))?;
        if !device.active {
            return Err(DomainError::validation("电子秤设备已停用").into());
        }
        let plu = normalize_plu_for_device(&request.plu, &device)?;
        let code = ProductScaleCode::new(actor.tenant_id, device.id, product_id, plu)?;
        Ok(scale_code_dto(
            ScaleWritePort::create_product_scale_code(
                self.writer.as_ref(),
                &code,
                actor.user_id,
                key,
            )
            .await?,
            &device,
        ))
    }

    pub async fn update_product_scale_code(
        &self,
        actor: ActorContext,
        product_id: jxc_domain::ProductId,
        code_id: jxc_domain::ProductScaleCodeId,
        request: UpdateProductScaleCodeRequest,
        key: &str,
    ) -> Result<ProductScaleCodeDto, AppError> {
        require_admin(actor.role)?;
        if let Some(binding) = self
            .goods
            .find_binding_for_product(actor.tenant_id, product_id)
            .await?
        {
            return self
                .update_sku_scale_code(actor, binding.sku_id, code_id, request, key)
                .await;
        }
        let mut code = self
            .scale
            .product_scale_code(actor.tenant_id, code_id)
            .await?
            .ok_or_else(|| DomainError::not_found("电子秤 PLU 不存在"))?;
        if code.product_id != product_id {
            return Err(DomainError::validation("PLU 不属于该商品").into());
        }
        let device = self
            .scale
            .device(actor.tenant_id, code.scale_device_id)
            .await?
            .ok_or_else(|| DomainError::not_found("电子秤设备不存在"))?;
        let plu = normalize_plu_for_device(&request.plu, &device)?;
        code.update(plu, request.active)?;
        Ok(scale_code_dto(
            ScaleWritePort::update_product_scale_code(
                self.writer.as_ref(),
                &code,
                actor.user_id,
                key,
            )
            .await?,
            &device,
        ))
    }

    pub async fn delete_product_scale_code(
        &self,
        actor: ActorContext,
        product_id: jxc_domain::ProductId,
        code_id: jxc_domain::ProductScaleCodeId,
        key: &str,
    ) -> Result<(), AppError> {
        require_admin(actor.role)?;
        if let Some(binding) = self
            .goods
            .find_binding_for_product(actor.tenant_id, product_id)
            .await?
        {
            return self
                .delete_sku_scale_code(actor, binding.sku_id, code_id, key)
                .await;
        }
        let code = self
            .scale
            .product_scale_code(actor.tenant_id, code_id)
            .await?
            .ok_or_else(|| DomainError::not_found("电子秤 PLU 不存在"))?;
        if code.product_id != product_id {
            return Err(DomainError::validation("PLU 不属于该商品").into());
        }
        ScaleWritePort::delete_product_scale_code(
            self.writer.as_ref(),
            actor.tenant_id,
            code_id,
            actor.user_id,
            key,
        )
        .await
    }

    pub async fn list_sku_scale_codes(
        &self,
        actor: ActorContext,
        sku_id: SkuId,
    ) -> Result<Vec<ProductScaleCodeDto>, AppError> {
        require_admin(actor.role)?;
        let (sku, goods) = self.require_active_sku(actor.tenant_id, sku_id).await?;
        let Some(binding) = self
            .goods
            .find_binding_for_sku(actor.tenant_id, sku_id)
            .await?
        else {
            return Ok(Vec::new());
        };
        let mut result = Vec::new();
        for code in self
            .scale
            .product_scale_codes(actor.tenant_id, binding.product_id)
            .await?
        {
            if code.sku_id != Some(sku_id) {
                continue;
            }
            let device = self
                .scale
                .device(actor.tenant_id, code.scale_device_id)
                .await?
                .ok_or_else(|| DomainError::not_found("电子秤设备不存在"))?;
            result.push(sku_scale_code_dto(code, &device, &sku, &goods));
        }
        Ok(result)
    }

    pub async fn create_sku_scale_code(
        &self,
        actor: ActorContext,
        sku_id: SkuId,
        request: CreateProductScaleCodeRequest,
        key: &str,
    ) -> Result<ProductScaleCodeDto, AppError> {
        require_admin(actor.role)?;
        let (sku, goods) = self.require_active_sku(actor.tenant_id, sku_id).await?;
        let binding = match self
            .goods
            .find_binding_for_sku(actor.tenant_id, sku_id)
            .await?
        {
            Some(binding) => binding,
            None => {
                self.goods
                    .ensure_legacy_product_for_sku(
                        actor.tenant_id,
                        sku_id,
                        actor.user_id,
                        &scale_bridge_key(actor.tenant_id, sku_id),
                    )
                    .await?
            }
        };
        let device = self
            .scale
            .device(
                actor.tenant_id,
                ScaleDeviceId::from(request.scale_device_id),
            )
            .await?
            .ok_or_else(|| DomainError::not_found("电子秤设备不存在"))?;
        if !device.active {
            return Err(DomainError::validation("电子秤设备已停用").into());
        }
        let plu = normalize_plu_for_device(&request.plu, &device)?;
        let code = ProductScaleCode::new(actor.tenant_id, device.id, binding.product_id, plu)?;
        let saved = ScaleWritePort::create_product_scale_code(
            self.writer.as_ref(),
            &code,
            actor.user_id,
            key,
        )
        .await?;
        if saved.sku_id != Some(sku_id) {
            return Err(
                DomainError::conflict("PLU 保存后的 SKU 与当前 SKU 不一致，请刷新后重试").into(),
            );
        }
        Ok(sku_scale_code_dto(saved, &device, &sku, &goods))
    }

    pub async fn update_sku_scale_code(
        &self,
        actor: ActorContext,
        sku_id: SkuId,
        code_id: jxc_domain::ProductScaleCodeId,
        request: UpdateProductScaleCodeRequest,
        key: &str,
    ) -> Result<ProductScaleCodeDto, AppError> {
        require_admin(actor.role)?;
        let (sku, goods) = self.require_active_sku(actor.tenant_id, sku_id).await?;
        let binding = self
            .goods
            .find_binding_for_sku(actor.tenant_id, sku_id)
            .await?;
        let mut code = self
            .scale
            .product_scale_code(actor.tenant_id, code_id)
            .await?
            .ok_or_else(|| DomainError::not_found("电子秤 PLU 不存在"))?;
        ensure_code_belongs_to_sku(&code, sku_id, binding.as_ref())?;
        let device = self
            .scale
            .device(actor.tenant_id, code.scale_device_id)
            .await?
            .ok_or_else(|| DomainError::not_found("电子秤设备不存在"))?;
        let plu = normalize_plu_for_device(&request.plu, &device)?;
        code.update(plu, request.active)?;
        let saved = ScaleWritePort::update_product_scale_code(
            self.writer.as_ref(),
            &code,
            actor.user_id,
            key,
        )
        .await?;
        Ok(sku_scale_code_dto(saved, &device, &sku, &goods))
    }

    pub async fn delete_sku_scale_code(
        &self,
        actor: ActorContext,
        sku_id: SkuId,
        code_id: jxc_domain::ProductScaleCodeId,
        key: &str,
    ) -> Result<(), AppError> {
        require_admin(actor.role)?;
        self.require_active_sku(actor.tenant_id, sku_id).await?;
        let binding = self
            .goods
            .find_binding_for_sku(actor.tenant_id, sku_id)
            .await?;
        let code = self
            .scale
            .product_scale_code(actor.tenant_id, code_id)
            .await?
            .ok_or_else(|| DomainError::not_found("电子秤 PLU 不存在"))?;
        ensure_code_belongs_to_sku(&code, sku_id, binding.as_ref())?;
        ScaleWritePort::delete_product_scale_code(
            self.writer.as_ref(),
            actor.tenant_id,
            code_id,
            actor.user_id,
            key,
        )
        .await
    }

    async fn require_active_sku(
        &self,
        tenant_id: TenantId,
        sku_id: SkuId,
    ) -> Result<(Sku, Goods), AppError> {
        let sku = self
            .goods
            .find_sku(tenant_id, sku_id)
            .await?
            .ok_or_else(|| DomainError::not_found("SKU 不存在或不属于当前租户"))?;
        if !sku.active {
            return Err(DomainError::validation("SKU 已停用").into());
        }
        let goods = self
            .goods
            .find_goods(tenant_id, sku.goods_id)
            .await?
            .ok_or_else(|| DomainError::not_found("物料不存在或不属于当前租户"))?;
        if !goods.active {
            return Err(DomainError::validation("物料已停用").into());
        }
        Ok((sku, goods))
    }

    pub async fn parse_barcode(
        &self,
        actor: ActorContext,
        request: ScaleBarcodeParseRequest,
    ) -> Result<ScaleBarcodeParseResultDto, AppError> {
        require_admin(actor.role)?;
        let device = match (request.device_id, request.device_code.as_deref()) {
            (Some(id), _) => self.scale.device(actor.tenant_id, id.into()).await?,
            (None, Some(code)) => {
                let code = code.trim().to_uppercase();
                self.scale.device_by_code(actor.tenant_id, &code).await?
            }
            (None, None) => {
                return Err(DomainError::validation("必须指定电子秤设备").into());
            }
        }
        .ok_or_else(|| DomainError::not_found("电子秤设备不存在"))?;
        let parsed = device.parse_barcode(&request.barcode)?;
        let code = self
            .scale
            .scale_code_by_plu(actor.tenant_id, device.id, &parsed.plu)
            .await?
            .filter(|code| code.active)
            .ok_or_else(|| DomainError::not_found("PLU 未绑定商品"))?;
        let product = self
            .products
            .find(actor.tenant_id, code.product_id)
            .await?
            .ok_or_else(|| DomainError::not_found("PLU 关联的商品不存在"))?;
        if !product.active {
            return Err(DomainError::validation("PLU 关联的商品已停用").into());
        }
        let display = self
            .catalog
            .display_alias(
                product.tenant_id,
                NameOwnerKind::Product,
                product.id.as_uuid(),
            )
            .await?;
        Ok(ScaleBarcodeParseResultDto {
            device_id: device.id.as_uuid(),
            device_code: device.code,
            device_name: device.name,
            plu: parsed.plu,
            value_kind: parsed.value_kind.as_str().into(),
            value: parsed.value,
            sku_id: code.sku_id.map(|id| id.as_uuid()),
            product: product_dto(product, display),
        })
    }

    async fn device_dto(&self, device: ScaleDevice) -> Result<ScaleDeviceDto, AppError> {
        let warehouse_name = match device.warehouse_id {
            Some(id) => self
                .warehouses
                .find(device.tenant_id, id)
                .await?
                .map(|warehouse| warehouse.name),
            None => None,
        };
        Ok(ScaleDeviceDto {
            id: device.id.as_uuid(),
            warehouse_id: device.warehouse_id.map(|id| id.as_uuid()),
            warehouse_name,
            code: device.code,
            name: device.name,
            barcode_prefix: device.rule.prefix,
            plu_length: device.rule.plu_length,
            value_kind: device.rule.value_kind.as_str().into(),
            value_digits: device.rule.value_digits,
            value_decimal_places: device.rule.value_decimal_places,
            check_digit: device.rule.check_digit,
            active: device.active,
            created_at: device.created_at,
            updated_at: device.updated_at,
        })
    }
}

fn scale_code_dto(code: ProductScaleCode, device: &ScaleDevice) -> ProductScaleCodeDto {
    let mut dto = base_scale_code_dto(code, device);
    dto.sku_code = None;
    dto.goods_name = None;
    dto
}

fn sku_scale_code_dto(
    code: ProductScaleCode,
    device: &ScaleDevice,
    sku: &Sku,
    goods: &Goods,
) -> ProductScaleCodeDto {
    let mut dto = base_scale_code_dto(code, device);
    dto.sku_code = Some(sku.sku_code.clone());
    dto.goods_name = Some(goods.name.clone());
    dto
}

fn base_scale_code_dto(code: ProductScaleCode, device: &ScaleDevice) -> ProductScaleCodeDto {
    ProductScaleCodeDto {
        id: code.id.as_uuid(),
        product_id: code.product_id.as_uuid(),
        sku_id: code.sku_id.map(|id| id.as_uuid()),
        sku_code: None,
        goods_name: None,
        scale_device_id: code.scale_device_id.as_uuid(),
        device_code: device.code.clone(),
        device_name: device.name.clone(),
        plu: code.plu,
        active: code.active,
        created_at: code.created_at,
        updated_at: code.updated_at,
    }
}

fn ensure_code_belongs_to_sku(
    code: &ProductScaleCode,
    sku_id: SkuId,
    binding: Option<&ProductSkuBinding>,
) -> Result<(), AppError> {
    let belongs = match code.sku_id {
        Some(saved_sku_id) => saved_sku_id == sku_id,
        None => binding.is_some_and(|binding| {
            binding.sku_id == sku_id && binding.product_id == code.product_id
        }),
    };
    if belongs {
        Ok(())
    } else {
        Err(DomainError::validation("PLU 不属于该 SKU").into())
    }
}

fn scale_bridge_key(tenant_id: TenantId, sku_id: SkuId) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"jxc-scale-legacy-product:");
    hasher.update(tenant_id.as_uuid().as_bytes());
    hasher.update(sku_id.as_uuid().as_bytes());
    let digest = hasher.finalize();
    let suffix: String = digest[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("scale-bridge-{suffix}")
}

fn normalize_plu_for_device(plu: &str, device: &ScaleDevice) -> Result<String, AppError> {
    let normalized: String = plu.chars().filter(|ch| !ch.is_whitespace()).collect();
    if normalized.is_empty()
        || normalized.len() > usize::from(device.rule.plu_length)
        || !normalized.chars().all(|ch| ch.is_ascii_digit())
    {
        return Err(DomainError::validation(format!(
            "PLU 必须是 1-{} 位数字",
            device.rule.plu_length
        ))
        .into());
    }
    Ok(format!(
        "{normalized:0>width$}",
        width = usize::from(device.rule.plu_length)
    ))
}
