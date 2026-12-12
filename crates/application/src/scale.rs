use std::sync::Arc;

use jxc_contracts::*;
use jxc_domain::{
    CatalogRepository, DomainError, NameOwnerKind, ProductRepository, ProductScaleCode,
    ScaleDevice, ScaleDeviceId, ScaleRepository, ScaleRule, ScaleValueKind, WarehouseRepository,
};

use crate::{ActorContext, AppError, ScaleWritePort, master_data::product_dto, require_admin};

pub struct ScaleService {
    scale: Arc<dyn ScaleRepository>,
    writer: Arc<dyn ScaleWritePort>,
    products: Arc<dyn ProductRepository>,
    warehouses: Arc<dyn WarehouseRepository>,
    catalog: Arc<dyn CatalogRepository>,
}

impl ScaleService {
    pub fn new(
        scale: Arc<dyn ScaleRepository>,
        writer: Arc<dyn ScaleWritePort>,
        products: Arc<dyn ProductRepository>,
        warehouses: Arc<dyn WarehouseRepository>,
        catalog: Arc<dyn CatalogRepository>,
    ) -> Self {
        Self {
            scale,
            writer,
            products,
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
            ScaleWritePort::create_product_scale_code(self.writer.as_ref(), &code, key).await?,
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
            ScaleWritePort::update_product_scale_code(self.writer.as_ref(), &code, key).await?,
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
            key,
        )
        .await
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
    ProductScaleCodeDto {
        id: code.id.as_uuid(),
        product_id: code.product_id.as_uuid(),
        sku_id: code.sku_id.map(|id| id.as_uuid()),
        scale_device_id: code.scale_device_id.as_uuid(),
        device_code: device.code.clone(),
        device_name: device.name.clone(),
        plu: code.plu,
        active: code.active,
        created_at: code.created_at,
        updated_at: code.updated_at,
    }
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
