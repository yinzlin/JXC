use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{CategoryId, DomainError, ProductAttributes, ProductId, ProductUnitId, TenantId};

/// 显式旧商品页本次允许同步到共享物料的字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoodsSyncField {
    Name,
    Unit,
    Active,
    Specification,
    Category,
    Image,
    ReferencePurchasePrice,
    ReferenceSalePrice,
}

pub fn should_sync_goods_field(
    previous: &Product,
    product: &Product,
    explicit_fields: Option<&[GoodsSyncField]>,
    field: GoodsSyncField,
) -> bool {
    if let Some(fields) = explicit_fields {
        return fields.contains(&field);
    }
    match field {
        GoodsSyncField::Name => previous.name != product.name,
        GoodsSyncField::Unit => previous.unit != product.unit,
        GoodsSyncField::Active => previous.active != product.active,
        GoodsSyncField::Specification => previous.specification != product.specification,
        GoodsSyncField::Category => previous.category_id != product.category_id,
        GoodsSyncField::Image => previous.image_url != product.image_url,
        GoodsSyncField::ReferencePurchasePrice => optional_decimal_changed(
            previous.attributes.reference_purchase_price,
            product.attributes.reference_purchase_price,
        ),
        GoodsSyncField::ReferenceSalePrice => optional_decimal_changed(
            previous.attributes.reference_sale_price,
            product.attributes.reference_sale_price,
        ),
    }
}

fn optional_decimal_changed(
    before: Option<rust_decimal::Decimal>,
    after: Option<rust_decimal::Decimal>,
) -> bool {
    match (before, after) {
        (Some(before), Some(after)) => before.normalize() != after.normalize(),
        (before, after) => before.is_some() != after.is_some(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Product {
    pub id: ProductId,
    pub tenant_id: TenantId,
    pub sku: String,
    pub name: String,
    pub specification: Option<String>,
    pub image_url: Option<String>,
    pub unit: String,
    pub base_unit_id: ProductUnitId,
    pub category_id: Option<CategoryId>,
    pub attributes: ProductAttributes,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Product {
    pub fn new(
        tenant_id: TenantId,
        sku: String,
        name: String,
        specification: Option<String>,
        unit: String,
    ) -> Result<Self, DomainError> {
        let sku = sku.trim().to_uppercase();
        let name = name.trim().to_string();
        let unit = unit.trim().to_string();
        if sku.is_empty() || sku.len() > 64 {
            return Err(DomainError::validation("SKU 长度必须为 1-64 个字符"));
        }
        if name.is_empty() || name.len() > 200 {
            return Err(DomainError::validation("商品名称长度必须为 1-200 个字符"));
        }
        if unit.len() > 20 {
            return Err(DomainError::validation("单位长度不能超过 20 个字符"));
        }
        let now = Utc::now();
        Ok(Self {
            id: ProductId::new(),
            tenant_id,
            sku,
            name,
            specification,
            image_url: None,
            unit,
            base_unit_id: ProductUnitId::new(),
            category_id: None,
            attributes: ProductAttributes::default(),
            active: true,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn new_with_category(
        tenant_id: TenantId,
        sku: String,
        name: String,
        specification: Option<String>,
        unit: String,
        category_id: Option<CategoryId>,
    ) -> Result<Self, DomainError> {
        let mut product = Self::new(tenant_id, sku, name, specification, unit)?;
        product.category_id = category_id;
        Ok(product)
    }

    /// 供跨仓储事务在写入前复核旧商品字段（应用服务通常已完成同样校验）。
    pub fn validate(&self) -> Result<(), DomainError> {
        let sku = self.sku.trim();
        if sku.is_empty() || sku.chars().count() > 64 {
            return Err(DomainError::validation("SKU 长度必须为 1-64 个字符"));
        }
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 200 {
            return Err(DomainError::validation("商品名称长度必须为 1-200 个字符"));
        }
        if self.unit.trim().chars().count() > 20 {
            return Err(DomainError::validation("单位长度不能超过 20 个字符"));
        }
        self.attributes.validate()?;
        Ok(())
    }

    pub fn update(
        &mut self,
        name: String,
        specification: Option<String>,
        unit: String,
        active: bool,
    ) -> Result<(), DomainError> {
        let name = name.trim().to_string();
        let unit = unit.trim().to_string();
        if name.is_empty() || name.len() > 200 {
            return Err(DomainError::validation("商品名称长度必须为 1-200 个字符"));
        }
        if unit.len() > 20 {
            return Err(DomainError::validation("单位长度不能超过 20 个字符"));
        }
        self.name = name;
        self.specification = specification;
        self.unit = unit;
        self.active = active;
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn update_with_category(
        &mut self,
        name: String,
        specification: Option<String>,
        unit: String,
        active: bool,
        category_id: Option<CategoryId>,
    ) -> Result<(), DomainError> {
        let name = name.trim().to_string();
        let unit = unit.trim().to_string();
        if name.is_empty() || name.len() > 200 {
            return Err(DomainError::validation("商品名称长度必须为 1-200 个字符"));
        }
        if unit.len() > 20 {
            return Err(DomainError::validation("单位长度不能超过 20 个字符"));
        }
        self.name = name;
        self.specification = specification;
        self.unit = unit;
        self.category_id = category_id;
        self.active = active;
        self.updated_at = Utc::now();
        Ok(())
    }
}
