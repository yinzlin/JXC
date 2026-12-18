use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{BomId, BomItemId, DomainError, GoodsId, TenantId};

#[derive(Debug, Clone, PartialEq)]
pub struct Bom {
    pub id: BomId,
    pub tenant_id: TenantId,
    pub goods_id: GoodsId,
    pub version: String,
    pub is_default: bool,
    pub is_enabled: bool,
    pub effective_from: DateTime<Utc>,
    pub effective_to: Option<DateTime<Utc>>,
    pub remark: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Bom {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tenant_id: TenantId,
        goods_id: GoodsId,
        version: String,
        is_default: bool,
        effective_from: DateTime<Utc>,
        effective_to: Option<DateTime<Utc>>,
        remark: Option<String>,
    ) -> Result<Self, DomainError> {
        let version = normalize_version(&version)?;
        let remark = normalize_remark(remark)?;
        validate_period(effective_from, effective_to)?;
        if is_default && effective_to.is_some_and(|to| to < Utc::now()) {
            return Err(DomainError::validation("默认 BOM 版本必须处于有效期内"));
        }
        let now = Utc::now();
        Ok(Self {
            id: BomId::new(),
            tenant_id,
            goods_id,
            version,
            is_default,
            is_enabled: true,
            effective_from,
            effective_to,
            remark,
            created_at: now,
            updated_at: now,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        version: String,
        is_default: bool,
        is_enabled: bool,
        effective_from: DateTime<Utc>,
        effective_to: Option<DateTime<Utc>>,
        remark: Option<String>,
    ) -> Result<(), DomainError> {
        let version = normalize_version(&version)?;
        let remark = normalize_remark(remark)?;
        validate_period(effective_from, effective_to)?;
        if is_default && !is_enabled {
            return Err(DomainError::validation("默认 BOM 版本必须保持启用"));
        }
        let now = Utc::now();
        if is_default && effective_to.is_some_and(|to| to < now) {
            return Err(DomainError::validation("默认 BOM 版本必须处于有效期内"));
        }
        self.version = version;
        self.is_default = is_default;
        self.is_enabled = is_enabled;
        self.effective_from = effective_from;
        self.effective_to = effective_to;
        self.remark = remark;
        self.updated_at = now;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BomItem {
    pub id: BomItemId,
    pub tenant_id: TenantId,
    pub bom_id: BomId,
    pub material_goods_id: GoodsId,
    pub quantity: Decimal,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl BomItem {
    pub fn new(
        tenant_id: TenantId,
        bom_id: BomId,
        material_goods_id: GoodsId,
        quantity: Decimal,
    ) -> Result<Self, DomainError> {
        if quantity <= Decimal::ZERO {
            return Err(DomainError::validation("BOM 子件用量必须大于 0"));
        }
        if quantity.scale() > 6 {
            return Err(DomainError::validation("BOM 子件用量最多保留 6 位小数"));
        }
        let now = Utc::now();
        Ok(Self {
            id: BomItemId::new(),
            tenant_id,
            bom_id,
            material_goods_id,
            quantity,
            created_at: now,
            updated_at: now,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BomStatus {
    Draft,
    Active,
    Disabled,
}

impl BomStatus {
    pub fn of(bom: &Bom) -> Self {
        if !bom.is_enabled {
            Self::Disabled
        } else if bom.is_default {
            Self::Active
        } else {
            Self::Draft
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }
}

fn normalize_version(value: &str) -> Result<String, DomainError> {
    let value = value.trim().to_string();
    if !(1..=32).contains(&value.chars().count()) {
        return Err(DomainError::validation("BOM 版本必须为 1–32 个字符"));
    }
    Ok(value)
}

fn normalize_remark(value: Option<String>) -> Result<Option<String>, DomainError> {
    let value = value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    if value
        .as_ref()
        .is_some_and(|value| value.chars().count() > 500)
    {
        return Err(DomainError::validation("BOM 备注不能超过 500 个字符"));
    }
    Ok(value)
}

fn validate_period(
    effective_from: DateTime<Utc>,
    effective_to: Option<DateTime<Utc>>,
) -> Result<(), DomainError> {
    if effective_to.is_some_and(|to| to < effective_from) {
        return Err(DomainError::validation("BOM 生效结束日期不能早于起始日期"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn bom(version: &str, is_default: bool, enabled: bool) -> Bom {
        Bom::new(
            TenantId::new(),
            GoodsId::new(),
            version.into(),
            is_default,
            Utc::now() - chrono::Duration::days(1),
            None,
            None,
        )
        .unwrap()
        .into_enabled(enabled)
    }

    impl Bom {
        fn into_enabled(mut self, enabled: bool) -> Self {
            self.is_enabled = enabled;
            self
        }
    }

    #[test]
    fn default_version_must_be_enabled_and_in_period() {
        let mut target = bom("V1", false, true);
        let error = target
            .update("V1".into(), true, false, target.effective_from, None, None)
            .unwrap_err();
        assert!(error.to_string().contains("默认 BOM 版本必须保持启用"));
        assert_eq!(BomStatus::of(&bom("V1", true, true)), BomStatus::Active);
        assert_eq!(BomStatus::of(&bom("V1", false, false)), BomStatus::Disabled);
    }

    #[test]
    fn bom_item_rejects_non_positive_or_over_precise_quantity() {
        let goods = GoodsId::new();
        assert!(BomItem::new(TenantId::new(), BomId::new(), goods, Decimal::ZERO).is_err());
        assert!(
            BomItem::new(
                TenantId::new(),
                BomId::new(),
                goods,
                Decimal::from_str("1.1234567").unwrap()
            )
            .is_err()
        );
        let item = BomItem::new(
            TenantId::new(),
            BomId::new(),
            goods,
            Decimal::from_str("1.500000").unwrap(),
        )
        .unwrap();
        assert_eq!(item.quantity.scale(), 6);
    }
}
