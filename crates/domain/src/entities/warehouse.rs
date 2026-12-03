use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{CategoryId, DomainError, TenantId, WarehouseAttributes, WarehouseId};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Warehouse {
    pub id: WarehouseId,
    pub tenant_id: TenantId,
    pub category_id: Option<CategoryId>,
    pub code: String,
    pub name: String,
    pub address: Option<String>,
    pub attributes: WarehouseAttributes,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Warehouse {
    pub fn new(
        tenant_id: TenantId,
        code: String,
        name: String,
        address: Option<String>,
    ) -> Result<Self, DomainError> {
        Self::new_with_category(tenant_id, code, name, address, None)
    }

    pub fn new_with_category(
        tenant_id: TenantId,
        code: String,
        name: String,
        address: Option<String>,
        category_id: Option<CategoryId>,
    ) -> Result<Self, DomainError> {
        let code = code.trim().to_uppercase();
        let name = name.trim().to_string();
        if code.is_empty() || code.len() > 32 {
            return Err(DomainError::validation("仓库编码长度必须为 1-32 个字符"));
        }
        if name.is_empty() || name.len() > 100 {
            return Err(DomainError::validation("仓库名称长度必须为 1-100 个字符"));
        }
        let now = Utc::now();
        Ok(Self {
            id: WarehouseId::new(),
            tenant_id,
            category_id,
            code,
            name,
            address,
            attributes: WarehouseAttributes::default(),
            active: true,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update(
        &mut self,
        name: String,
        address: Option<String>,
        active: bool,
    ) -> Result<(), DomainError> {
        self.update_with_category(name, address, active, self.category_id)
    }

    pub fn update_with_category(
        &mut self,
        name: String,
        address: Option<String>,
        active: bool,
        category_id: Option<CategoryId>,
    ) -> Result<(), DomainError> {
        let name = name.trim().to_string();
        if name.is_empty() || name.len() > 100 {
            return Err(DomainError::validation("仓库名称长度必须为 1-100 个字符"));
        }
        self.name = name;
        self.address = address;
        self.active = active;
        self.category_id = category_id;
        self.updated_at = Utc::now();
        Ok(())
    }
}
