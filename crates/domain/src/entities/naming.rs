use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{AliasId, DomainError, TenantId, UserId};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NameOwnerKind {
    Product,
    Partner,
    Warehouse,
}

impl NameOwnerKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Product => "product",
            Self::Partner => "partner",
            Self::Warehouse => "warehouse",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AliasType {
    Name,
    Code,
}

impl AliasType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Code => "code",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AliasSource {
    Manual,
    Rename,
}

impl AliasSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Rename => "rename",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Alias {
    pub id: AliasId,
    pub tenant_id: TenantId,
    pub owner_kind: NameOwnerKind,
    pub owner_id: Uuid,
    /// 商品别名关联的物料本体；往来单位/仓库别名为 None。
    pub goods_id: Option<crate::GoodsId>,
    pub alias_type: AliasType,
    pub name: String,
    pub sort_order: i32,
    pub source: AliasSource,
    pub active: bool,
    pub historical_changed_at: Option<DateTime<Utc>>,
    pub changed_by: Option<UserId>,
    pub reason: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Alias {
    pub fn new(
        tenant_id: TenantId,
        owner_kind: NameOwnerKind,
        owner_id: Uuid,
        name: String,
    ) -> Result<Self, DomainError> {
        Self::new_with_type(tenant_id, owner_kind, owner_id, AliasType::Name, name)
    }

    pub fn new_with_type(
        tenant_id: TenantId,
        owner_kind: NameOwnerKind,
        owner_id: Uuid,
        alias_type: AliasType,
        name: String,
    ) -> Result<Self, DomainError> {
        if alias_type == AliasType::Code && owner_kind != NameOwnerKind::Partner {
            return Err(DomainError::validation("只有往来单位支持编码别名"));
        }
        let name = normalize_alias(name, alias_type)?;
        let now = Utc::now();
        Ok(Self {
            id: AliasId::new(),
            tenant_id,
            owner_kind,
            owner_id,
            goods_id: None,
            alias_type,
            name,
            sort_order: 0,
            source: AliasSource::Manual,
            active: true,
            historical_changed_at: None,
            changed_by: None,
            reason: None,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn renamed(
        tenant_id: TenantId,
        owner_kind: NameOwnerKind,
        owner_id: Uuid,
        old_name: String,
        changed_by: Option<UserId>,
        changed_at: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        let name = normalize_alias(old_name, AliasType::Name)?;
        Ok(Self {
            id: AliasId::new(),
            tenant_id,
            owner_kind,
            owner_id,
            goods_id: None,
            alias_type: AliasType::Name,
            name,
            sort_order: 0,
            source: AliasSource::Rename,
            active: true,
            historical_changed_at: Some(changed_at),
            changed_by,
            reason: None,
            created_at: changed_at,
            updated_at: changed_at,
        })
    }

    pub fn update(
        &mut self,
        name: String,
        active: bool,
        sort_order: i32,
    ) -> Result<(), DomainError> {
        if self.source == AliasSource::Rename {
            return Err(DomainError::validation("历史名称别名只读，不能修改或删除"));
        }
        if sort_order <= 0 {
            return Err(DomainError::validation("别名顺序号必须大于 0"));
        }
        self.name = normalize_alias(name, self.alias_type)?;
        self.active = active;
        self.sort_order = sort_order;
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn assign_sort_order(&mut self, sort_order: i32) -> Result<(), DomainError> {
        if sort_order <= 0 {
            return Err(DomainError::validation("别名顺序号必须大于 0"));
        }
        self.sort_order = sort_order;
        Ok(())
    }
}

fn normalize_alias(name: String, alias_type: AliasType) -> Result<String, DomainError> {
    let name = name.trim().to_string();
    let max_len = if alias_type == AliasType::Code {
        64
    } else {
        200
    };
    if name.is_empty() || name.len() > max_len {
        return Err(DomainError::validation(format!(
            "别名长度必须为 1-{max_len} 个字符"
        )));
    }
    Ok(name)
}
