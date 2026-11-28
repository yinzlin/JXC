use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{DomainError, ProductId, TenantId};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Product {
    pub id: ProductId,
    pub tenant_id: TenantId,
    pub sku: String,
    pub name: String,
    pub specification: Option<String>,
    pub unit: String,
    pub active: bool,
    pub metadata: Value,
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
        metadata: Value,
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
        if unit.is_empty() || unit.len() > 20 {
            return Err(DomainError::validation("单位长度必须为 1-20 个字符"));
        }
        let now = Utc::now();
        Ok(Self {
            id: ProductId::new(),
            tenant_id,
            sku,
            name,
            specification,
            unit,
            active: true,
            metadata,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update(
        &mut self,
        name: String,
        specification: Option<String>,
        unit: String,
        active: bool,
        metadata: Value,
    ) -> Result<(), DomainError> {
        let name = name.trim().to_string();
        let unit = unit.trim().to_string();
        if name.is_empty() || name.len() > 200 {
            return Err(DomainError::validation("商品名称长度必须为 1-200 个字符"));
        }
        if unit.is_empty() || unit.len() > 20 {
            return Err(DomainError::validation("单位长度必须为 1-20 个字符"));
        }
        self.name = name;
        self.specification = specification;
        self.unit = unit;
        self.active = active;
        self.metadata = metadata;
        self.updated_at = Utc::now();
        Ok(())
    }
}
