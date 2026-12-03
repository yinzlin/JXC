use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{CategoryId, DomainError, PartnerAttributes, PartnerId, TenantId};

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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum PartnerRole {
    Customer,
    Supplier,
}

impl PartnerRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Customer => "customer",
            Self::Supplier => "supplier",
        }
    }

    pub fn from_kind(kind: PartnerKind) -> Self {
        match kind {
            PartnerKind::Customer => Self::Customer,
            PartnerKind::Supplier => Self::Supplier,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Partner {
    pub id: PartnerId,
    pub tenant_id: TenantId,
    pub kind: PartnerKind,
    pub roles: BTreeSet<PartnerRole>,
    pub category_id: Option<CategoryId>,
    pub attributes: PartnerAttributes,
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
        Self::new_with_roles_and_category(
            tenant_id,
            BTreeSet::from([PartnerRole::from_kind(kind)]),
            code,
            name,
            contact_name,
            phone,
            None,
        )
    }

    pub fn new_with_roles_and_category(
        tenant_id: TenantId,
        roles: BTreeSet<PartnerRole>,
        code: String,
        name: String,
        contact_name: Option<String>,
        phone: Option<String>,
        category_id: Option<CategoryId>,
    ) -> Result<Self, DomainError> {
        if roles.is_empty() {
            return Err(DomainError::validation("往来单位至少需要一种角色"));
        }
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
        let kind = compatibility_kind(&roles);
        let now = Utc::now();
        Ok(Self {
            id: PartnerId::new(),
            tenant_id,
            kind,
            roles,
            category_id,
            attributes: PartnerAttributes::default(),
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
        self.update_with_roles_and_category(
            name,
            contact_name,
            phone,
            active,
            self.roles.clone(),
            self.category_id,
        )
    }

    pub fn update_with_roles_and_category(
        &mut self,
        name: String,
        contact_name: Option<String>,
        phone: Option<String>,
        active: bool,
        roles: BTreeSet<PartnerRole>,
        category_id: Option<CategoryId>,
    ) -> Result<(), DomainError> {
        if roles.is_empty() {
            return Err(DomainError::validation("往来单位至少需要一种角色"));
        }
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
        self.roles = roles;
        self.kind = compatibility_kind(&self.roles);
        self.category_id = category_id;
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn has_role(&self, role: PartnerRole) -> bool {
        self.roles.contains(&role)
    }
}

pub fn compatibility_kind(roles: &BTreeSet<PartnerRole>) -> PartnerKind {
    if roles.contains(&PartnerRole::Supplier) {
        PartnerKind::Supplier
    } else {
        PartnerKind::Customer
    }
}
