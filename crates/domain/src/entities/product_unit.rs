use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{DomainError, ProductId, ProductUnitId, TenantId, UnitSnapshot, validate_unit_factor};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductUnit {
    pub id: ProductUnitId,
    pub tenant_id: TenantId,
    pub product_id: ProductId,
    pub name: String,
    pub factor_to_base: Decimal,
    pub is_base: bool,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl ProductUnit {
    pub fn new_base(
        tenant_id: TenantId,
        product_id: ProductId,
        name: String,
    ) -> Result<Self, DomainError> {
        Self::new(tenant_id, product_id, name, Decimal::ONE, true)
    }

    pub fn new(
        tenant_id: TenantId,
        product_id: ProductId,
        name: String,
        factor_to_base: Decimal,
        is_base: bool,
    ) -> Result<Self, DomainError> {
        let name = name.trim().to_string();
        if name.is_empty() || name.len() > 20 {
            return Err(DomainError::validation("单位名称长度必须为 1-20 个字符"));
        }
        validate_unit_factor(factor_to_base)?;
        if is_base && factor_to_base != Decimal::ONE {
            return Err(DomainError::validation("基准单位换算率必须为 1"));
        }
        let now = Utc::now();
        Ok(Self {
            id: ProductUnitId::new(),
            tenant_id,
            product_id,
            name,
            factor_to_base,
            is_base,
            active: true,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update(
        &mut self,
        name: String,
        factor_to_base: Decimal,
        active: bool,
    ) -> Result<(), DomainError> {
        if self.is_base && (!active || factor_to_base != Decimal::ONE) {
            return Err(DomainError::validation("基准单位不能停用且换算率必须为 1"));
        }
        validate_unit_factor(factor_to_base)?;
        let name = name.trim().to_string();
        if name.is_empty() || name.len() > 20 {
            return Err(DomainError::validation("单位名称长度必须为 1-20 个字符"));
        }
        self.name = name;
        self.factor_to_base = factor_to_base;
        self.active = active;
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn snapshot(&self) -> UnitSnapshot {
        UnitSnapshot {
            unit_id: Some(self.id),
            name: self.name.clone(),
            factor: self.factor_to_base,
        }
    }
}
