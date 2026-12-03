use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{CategoryId, DomainError, ProductAttributes, ProductId, ProductUnitId, TenantId};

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
