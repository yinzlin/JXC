use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{DomainError, TenantId, WarehouseId};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Warehouse {
    pub id: WarehouseId,
    pub tenant_id: TenantId,
    pub code: String,
    pub name: String,
    pub address: Option<String>,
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
            code,
            name,
            address,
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
        let name = name.trim().to_string();
        if name.is_empty() || name.len() > 100 {
            return Err(DomainError::validation("仓库名称长度必须为 1-100 个字符"));
        }
        self.name = name;
        self.address = address;
        self.active = active;
        self.updated_at = Utc::now();
        Ok(())
    }
}
