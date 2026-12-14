use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{CategoryId, DomainError, GoodsId, Price6, Rate6, SkuId, SkuUnitId, TenantId, UnitId};

/// Material identity. Packaging and transaction units belong to `Sku`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Goods {
    pub id: GoodsId,
    pub tenant_id: TenantId,
    pub category_id: Option<CategoryId>,
    pub goods_code: String,
    pub name: String,
    pub spec_base: Option<String>,
    pub image_url: Option<String>,
    pub base_unit_id: Option<UnitId>,
    pub base_unit_name: String,
    pub flags: GoodsFlags,
    pub reference_purchase_price: Option<Price6>,
    pub reference_sale_price: Option<Price6>,
    pub minimum_stock: Option<crate::Qty4>,
    pub maximum_stock: Option<crate::Qty4>,
    pub tax_rate: Rate6,
    pub note: Option<String>,
    pub active: bool,
    pub merged_to_goods_id: Option<GoodsId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GoodsFlags {
    pub has_batch: bool,
    pub has_expire: bool,
    pub has_serial_number: bool,
    pub is_service: bool,
    pub is_bom_root: bool,
    pub purchase_allowed: bool,
    pub sales_allowed: bool,
    pub production_consumable: bool,
    pub manufactured: bool,
    pub track_inventory: bool,
    pub allow_negative_stock: bool,
}

impl Default for Goods {
    fn default() -> Self {
        let now = Utc::now();
        Self {
            id: GoodsId::new(),
            tenant_id: TenantId::new(),
            category_id: None,
            goods_code: String::new(),
            name: String::new(),
            spec_base: None,
            image_url: None,
            base_unit_id: None,
            base_unit_name: String::new(),
            flags: GoodsFlags {
                purchase_allowed: true,
                sales_allowed: true,
                track_inventory: true,
                ..GoodsFlags::default()
            },
            reference_purchase_price: None,
            reference_sale_price: None,
            minimum_stock: None,
            maximum_stock: None,
            tax_rate: Rate6::ZERO,
            note: None,
            active: true,
            merged_to_goods_id: None,
            created_at: now,
            updated_at: now,
        }
    }
}

impl Goods {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tenant_id: TenantId,
        goods_code: impl Into<String>,
        name: impl Into<String>,
        spec_base: Option<String>,
        base_unit_name: impl Into<String>,
        category_id: Option<CategoryId>,
        flags: GoodsFlags,
    ) -> Result<Self, DomainError> {
        let goods = Self {
            tenant_id,
            goods_code: normalize_code(goods_code, "物料编码", 64)?,
            name: normalize_name(name, "物料名称", 200)?,
            spec_base: normalize_optional(spec_base, "基本规格", 1000)?,
            base_unit_name: normalize_name(base_unit_name, "基准单位", 20)?,
            category_id,
            flags,
            ..Self::default()
        };
        goods.validate()?;
        Ok(goods)
    }

    /// 旧商品页同步共享规格时复用同一套物料规范化规则。
    pub fn normalize_spec_base(value: Option<String>) -> Result<Option<String>, DomainError> {
        normalize_optional(value, "基本规格", 1000)
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        normalize_code(&self.goods_code, "物料编码", 64)?;
        normalize_name(&self.name, "物料名称", 200)?;
        normalize_optional(self.spec_base.clone(), "基本规格", 1000)?;
        normalize_name(&self.base_unit_name, "基准单位", 20)?;
        if self.flags.has_expire && !self.flags.has_batch {
            return Err(DomainError::validation("启用效期管理前必须启用批次管理"));
        }
        if self.flags.is_service && self.flags.track_inventory {
            return Err(DomainError::validation("服务类物料不能启用库存跟踪"));
        }
        if self.merged_to_goods_id == Some(self.id) {
            return Err(DomainError::validation("物料不能合并到自身"));
        }
        self.tax_rate.require_non_negative()?;
        if self.tax_rate > Rate6::from_raw(1_000_000) {
            return Err(DomainError::validation("税率不能大于 100%"));
        }
        if let (Some(min), Some(max)) = (self.minimum_stock, self.maximum_stock)
            && min > max
        {
            return Err(DomainError::validation("最低库存不能大于最高库存"));
        }
        Ok(())
    }

    pub fn merge_into(&mut self, target: GoodsId) -> Result<(), DomainError> {
        if target == self.id {
            return Err(DomainError::validation("物料不能合并到自身"));
        }
        if self.merged_to_goods_id.is_some() {
            return Err(DomainError::validation("源物料已经合并，不能重复合并"));
        }
        self.active = false;
        self.merged_to_goods_id = Some(target);
        self.updated_at = Utc::now();
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Sku {
    pub id: SkuId,
    pub tenant_id: TenantId,
    pub goods_id: GoodsId,
    pub sku_code: String,
    pub barcode: Option<String>,
    pub package_spec: Option<String>,
    pub unit_id: Option<UnitId>,
    pub unit_name: String,
    pub conversion_rate: Rate6,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Sku {
    pub fn new(
        tenant_id: TenantId,
        goods_id: GoodsId,
        sku_code: impl Into<String>,
        unit_name: impl Into<String>,
        conversion_rate: Rate6,
        package_spec: Option<String>,
        barcode: Option<String>,
    ) -> Result<Self, DomainError> {
        let now = Utc::now();
        let sku = Self {
            id: SkuId::new(),
            tenant_id,
            goods_id,
            sku_code: normalize_code(sku_code, "SKU 编码", 64)?,
            barcode: normalize_optional(barcode, "条码", 128)?,
            package_spec: normalize_optional(package_spec, "包装规格", 200)?,
            unit_id: None,
            unit_name: normalize_name(unit_name, "交易单位", 20)?,
            conversion_rate,
            active: true,
            created_at: now,
            updated_at: now,
        };
        sku.validate()?;
        Ok(sku)
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        normalize_code(&self.sku_code, "SKU 编码", 64)?;
        normalize_name(&self.unit_name, "交易单位", 20)?;
        normalize_optional(self.barcode.clone(), "条码", 128)?;
        normalize_optional(self.package_spec.clone(), "包装规格", 200)?;
        if self.conversion_rate.raw() <= 0 {
            return Err(DomainError::validation("SKU 换算率必须大于 0"));
        }
        Ok(())
    }

    pub fn deactivate(&mut self) {
        self.active = false;
        self.updated_at = Utc::now();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SkuUnit {
    pub id: SkuUnitId,
    pub tenant_id: TenantId,
    pub sku_id: SkuId,
    pub name: String,
    pub factor_to_base: Rate6,
    pub is_base: bool,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl SkuUnit {
    pub fn new(
        tenant_id: TenantId,
        sku_id: SkuId,
        name: impl Into<String>,
        factor_to_base: Rate6,
        is_base: bool,
    ) -> Result<Self, DomainError> {
        if factor_to_base.raw() <= 0 {
            return Err(DomainError::validation("单位换算率必须大于 0"));
        }
        if is_base && factor_to_base != Rate6::from_raw(1_000_000) {
            return Err(DomainError::validation("基准单位的换算率必须为 1"));
        }
        let now = Utc::now();
        Ok(Self {
            id: SkuUnitId::new(),
            tenant_id,
            sku_id,
            name: normalize_name(name, "单位名称", 32)?,
            factor_to_base,
            is_base,
            active: true,
            created_at: now,
            updated_at: now,
        })
    }
}

fn normalize_code(
    value: impl Into<String>,
    label: &str,
    max_chars: usize,
) -> Result<String, DomainError> {
    let value = value.into().trim().to_uppercase();
    if value.is_empty() || value.chars().count() > max_chars {
        return Err(DomainError::validation(format!(
            "{label}长度必须为 1-{max_chars} 个字符"
        )));
    }
    Ok(value)
}

fn normalize_name(
    value: impl Into<String>,
    label: &str,
    max_chars: usize,
) -> Result<String, DomainError> {
    let value = value.into().trim().to_string();
    if value.is_empty() || value.chars().count() > max_chars {
        return Err(DomainError::validation(format!(
            "{label}长度必须为 1-{max_chars} 个字符"
        )));
    }
    Ok(value)
}

fn normalize_optional(
    value: Option<String>,
    label: &str,
    max_chars: usize,
) -> Result<Option<String>, DomainError> {
    let value = value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    if value
        .as_ref()
        .is_some_and(|value| value.chars().count() > max_chars)
    {
        return Err(DomainError::validation(format!(
            "{label}不能超过 {max_chars} 个字符"
        )));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DeactivationImpact, Qty4};

    #[test]
    fn expiry_requires_batch_and_service_cannot_track_stock() {
        let mut flags = GoodsFlags {
            has_expire: true,
            ..GoodsFlags::default()
        };
        assert!(Goods::new(TenantId::new(), "G001", "鸡蛋", None, "枚", None, flags,).is_err());
        flags.has_batch = true;
        assert!(Goods::new(TenantId::new(), "G001", "鸡蛋", None, "枚", None, flags).is_ok());

        let invalid_service = GoodsFlags {
            is_service: true,
            track_inventory: true,
            ..GoodsFlags::default()
        };
        assert!(
            Goods::new(
                TenantId::new(),
                "S000",
                "错误服务",
                None,
                "次",
                None,
                invalid_service
            )
            .is_err()
        );
        let service = GoodsFlags {
            is_service: true,
            track_inventory: false,
            purchase_allowed: false,
            sales_allowed: true,
            ..GoodsFlags::default()
        };
        assert!(
            Goods::new(
                TenantId::new(),
                "S001",
                "配送服务",
                None,
                "次",
                None,
                service
            )
            .is_ok()
        );
    }

    #[test]
    fn shared_spec_normalization_trims_blank_and_rejects_over_limit() {
        assert_eq!(
            Goods::normalize_spec_base(Some("  500 ml  ".into()))
                .unwrap()
                .as_deref(),
            Some("500 ml")
        );
        assert_eq!(Goods::normalize_spec_base(Some("   ".into())), Ok(None));
        assert!(Goods::normalize_spec_base(Some("规".repeat(1001))).is_err());
    }

    #[test]
    fn goods_edit_validation_and_deactivation_impact_use_full_counts() {
        let mut goods = Goods::new(
            TenantId::new(),
            "G-EDIT",
            "物料",
            None,
            "枚",
            None,
            GoodsFlags::default(),
        )
        .unwrap();
        goods.name = "  ".into();
        assert!(goods.validate().is_err());
        goods.name = "已修正".into();
        goods.flags.has_expire = true;
        assert!(goods.validate().is_err());
        goods.flags.has_batch = true;
        assert!(goods.validate().is_ok());
        goods.minimum_stock = Some(Qty4::from_raw(20_000));
        goods.maximum_stock = Some(Qty4::from_raw(10_000));
        assert!(goods.validate().is_err());

        let impact = DeactivationImpact {
            open_stock_bills: vec!["BILL-1".into()],
            open_stock_bill_count: 2,
            ..DeactivationImpact::default()
        };
        assert!(impact.blocked());
        let message = impact.message();
        assert!(message.contains("共 2 张"));
        assert!(message.contains("BILL-1"));
        assert!(message.contains("等"));
        assert!(!DeactivationImpact::default().blocked());
    }

    #[test]
    fn sku_edit_validation_and_deactivation_preserve_code_and_identity() {
        let mut sku = Sku::new(
            TenantId::new(),
            GoodsId::new(),
            "SKU-EDIT",
            "箱",
            Rate6::from_raw(30_000_000),
            Some("30枚".into()),
            Some("6900000000009".into()),
        )
        .unwrap();
        sku.package_spec = Some("x".repeat(201));
        assert!(sku.validate().is_err());
        sku.package_spec = Some("30 枚/箱".into());
        sku.conversion_rate = Rate6::ZERO;
        assert!(sku.validate().is_err());
        sku.conversion_rate = Rate6::from_raw(30_000_000);
        sku.deactivate();
        sku.validate().unwrap();
        assert!(!sku.active);
        assert_eq!(sku.sku_code, "SKU-EDIT");
    }

    #[test]
    fn sku_requires_positive_conversion_and_base_unit_rate_one() {
        let goods_id = GoodsId::new();
        assert!(
            Sku::new(
                TenantId::new(),
                goods_id,
                "SKU001",
                "箱",
                Rate6::ZERO,
                None,
                None,
            )
            .is_err()
        );
        assert!(
            SkuUnit::new(
                TenantId::new(),
                SkuId::new(),
                "基准",
                Rate6::from_raw(2_000_000),
                true,
            )
            .is_err()
        );
    }
}
