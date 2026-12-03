use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::{CategoryId, DomainError, TenantId};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CategoryKind {
    Product,
    Partner,
    Warehouse,
}

impl CategoryKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Product => "product",
            Self::Partner => "partner",
            Self::Warehouse => "warehouse",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Category {
    pub id: CategoryId,
    pub tenant_id: TenantId,
    pub kind: CategoryKind,
    pub parent_id: Option<CategoryId>,
    pub code: String,
    pub name: String,
    pub sort_order: i32,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Category {
    pub fn new(
        tenant_id: TenantId,
        kind: CategoryKind,
        parent_id: Option<CategoryId>,
        code: String,
        name: String,
        sort_order: i32,
    ) -> Result<Self, DomainError> {
        let code = code.trim().to_uppercase();
        let name = name.trim().to_string();
        if code.is_empty() || code.len() > 64 {
            return Err(DomainError::validation("分类编码长度必须为 1-64 个字符"));
        }
        if name.is_empty() || name.len() > 100 {
            return Err(DomainError::validation("分类名称长度必须为 1-100 个字符"));
        }
        let now = Utc::now();
        Ok(Self {
            id: CategoryId::new(),
            tenant_id,
            kind,
            parent_id,
            code,
            name,
            sort_order,
            active: true,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update(
        &mut self,
        parent_id: Option<CategoryId>,
        name: String,
        sort_order: i32,
        active: bool,
    ) -> Result<(), DomainError> {
        if self.parent_id == Some(self.id) || parent_id == Some(self.id) {
            return Err(DomainError::validation("分类不能作为自身的父分类"));
        }
        let name = name.trim().to_string();
        if name.is_empty() || name.len() > 100 {
            return Err(DomainError::validation("分类名称长度必须为 1-100 个字符"));
        }
        self.parent_id = parent_id;
        self.name = name;
        self.sort_order = sort_order;
        self.active = active;
        self.updated_at = Utc::now();
        Ok(())
    }
}

pub fn validate_category_parent(
    categories: &[Category],
    kind: CategoryKind,
    parent_id: Option<CategoryId>,
) -> Result<(), DomainError> {
    if let Some(parent_id) = parent_id {
        let parent = categories
            .iter()
            .find(|category| category.id == parent_id)
            .ok_or_else(|| DomainError::validation("父分类不存在或不属于当前租户和类型"))?;
        if parent.kind != kind || !parent.active {
            return Err(DomainError::validation("父分类类型不匹配或已停用"));
        }
    }
    Ok(())
}

pub fn validate_category_tree(categories: &[Category]) -> Result<(), DomainError> {
    for category in categories {
        if let Some(parent_id) = category.parent_id {
            let parent = categories
                .iter()
                .find(|candidate| candidate.id == parent_id)
                .ok_or_else(|| DomainError::validation("分类树存在无效父节点"))?;
            if parent.kind != category.kind {
                return Err(DomainError::validation("父分类类型不匹配"));
            }
        }
        let mut current = Some(category.id);
        let mut depth = 0usize;
        let mut seen = HashSet::new();
        while let Some(id) = current {
            if !seen.insert(id) {
                return Err(DomainError::validation("分类不能移动到自身或后代下"));
            }
            let node = categories
                .iter()
                .find(|candidate| candidate.id == id)
                .ok_or_else(|| DomainError::validation("分类树存在无效父节点"))?;
            depth += 1;
            if depth > 16 {
                return Err(DomainError::validation("分类最大深度为 16 层"));
            }
            current = node.parent_id;
        }
    }
    Ok(())
}
