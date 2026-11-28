use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{DomainError, PartnerId, TenantId};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PartnerKind {
    Customer,
    Supplier,
}

impl PartnerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Customer => "customer",
            Self::Supplier => "supplier",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Partner {
    pub id: PartnerId,
    pub tenant_id: TenantId,
    pub kind: PartnerKind,
    pub code: String,
    pub name: String,
    pub contact_name: Option<String>,
    pub phone: Option<String>,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Partner {
    pub fn new(
        tenant_id: TenantId,
        kind: PartnerKind,
        code: String,
        name: String,
        contact_name: Option<String>,
        phone: Option<String>,
    ) -> Result<Self, DomainError> {
        let code = code.trim().to_uppercase();
        let name = name.trim().to_string();
        if code.is_empty() || code.len() > 32 {
            return Err(DomainError::validation(
                "往来单位编码长度必须为 1-32 个字符",
            ));
        }
        if name.is_empty() || name.len() > 200 {
            return Err(DomainError::validation(
                "往来单位名称长度必须为 1-200 个字符",
            ));
        }
        let now = Utc::now();
        Ok(Self {
            id: PartnerId::new(),
            tenant_id,
            kind,
            code,
            name,
            contact_name,
            phone,
            active: true,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update(
        &mut self,
        name: String,
        contact_name: Option<String>,
        phone: Option<String>,
        active: bool,
    ) -> Result<(), DomainError> {
        let name = name.trim().to_string();
        if name.is_empty() || name.len() > 200 {
            return Err(DomainError::validation(
                "往来单位名称长度必须为 1-200 个字符",
            ));
        }
        self.name = name;
        self.contact_name = contact_name;
        self.phone = phone;
        self.active = active;
        self.updated_at = Utc::now();
        Ok(())
    }
}
