use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{DomainError, ProductId, TenantId};

pub const FOOD_EXTENSION_SETTING_KEY: &str = "industry.food.enabled";

/// 食品扩展能力默认全部关闭；启用某项能力前应先接入对应库存与单据校验。
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FoodCapabilities {
    pub track_batch: bool,
    pub track_expiry: bool,
    pub require_origin: bool,
    pub require_quarantine: bool,
}

/// 食品商品档案独立于通用商品主表，避免行业字段污染所有行业的基础资料。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FoodProductProfile {
    pub id: Uuid,
    pub tenant_id: TenantId,
    pub product_id: ProductId,
    pub shelf_life_days: Option<i32>,
    pub capabilities: FoodCapabilities,
    pub storage_condition: Option<String>,
    pub origin: Option<String>,
    pub allergens: Option<String>,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl FoodProductProfile {
    pub fn new(
        tenant_id: TenantId,
        product_id: ProductId,
        shelf_life_days: Option<i32>,
        capabilities: FoodCapabilities,
        storage_condition: Option<String>,
        origin: Option<String>,
        allergens: Option<String>,
    ) -> Result<Self, DomainError> {
        let now = Utc::now();
        let mut profile = Self {
            id: Uuid::new_v4(),
            tenant_id,
            product_id,
            shelf_life_days,
            capabilities,
            storage_condition,
            origin,
            allergens,
            active: true,
            created_at: now,
            updated_at: now,
        };
        profile.normalize()?;
        Ok(profile)
    }

    pub fn update(
        &mut self,
        shelf_life_days: Option<i32>,
        capabilities: FoodCapabilities,
        storage_condition: Option<String>,
        origin: Option<String>,
        allergens: Option<String>,
        active: bool,
    ) -> Result<(), DomainError> {
        self.shelf_life_days = shelf_life_days;
        self.capabilities = capabilities;
        self.storage_condition = storage_condition;
        self.origin = origin;
        self.allergens = allergens;
        self.active = active;
        self.updated_at = Utc::now();
        self.normalize()
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        if self
            .shelf_life_days
            .is_some_and(|days| !(1..=36_500).contains(&days))
        {
            return Err(DomainError::validation("保质期必须在 1 到 36500 天之间"));
        }
        if self.capabilities.track_expiry && self.shelf_life_days.is_none() {
            return Err(DomainError::validation("启用效期管理时必须填写保质期"));
        }
        if self.capabilities.require_origin
            && self
                .origin
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
        {
            return Err(DomainError::validation("启用产地必填时必须填写产地"));
        }
        for (label, value, max) in [
            ("储存条件", self.storage_condition.as_deref(), 100),
            ("产地", self.origin.as_deref(), 200),
            ("过敏原", self.allergens.as_deref(), 500),
        ] {
            if value.is_some_and(|value| value.chars().count() > max) {
                return Err(DomainError::validation(format!(
                    "{label}长度不能超过 {max} 个字符"
                )));
            }
        }
        Ok(())
    }

    fn normalize(&mut self) -> Result<(), DomainError> {
        for value in [
            &mut self.storage_condition,
            &mut self.origin,
            &mut self.allergens,
        ] {
            *value = value
                .take()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty());
        }
        self.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_and_origin_capabilities_require_their_profile_fields() {
        let tenant_id = TenantId::new();
        let product_id = ProductId::new();
        let error = FoodProductProfile::new(
            tenant_id,
            product_id,
            None,
            FoodCapabilities {
                track_expiry: true,
                ..FoodCapabilities::default()
            },
            None,
            None,
            None,
        )
        .unwrap_err();
        assert!(error.to_string().contains("保质期"));

        let error = FoodProductProfile::new(
            tenant_id,
            product_id,
            Some(180),
            FoodCapabilities {
                require_origin: true,
                ..FoodCapabilities::default()
            },
            None,
            None,
            None,
        )
        .unwrap_err();
        assert!(error.to_string().contains("产地"));
    }
}
