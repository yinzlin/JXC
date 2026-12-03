use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{DictionaryEntryId, DomainError, EmployeeId, UnitGroupId};

/// 商品通用业务属性；行业专属属性应通过独立扩展档案维护。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductAttributes {
    pub purchase_allowed: bool,
    pub sales_allowed: bool,
    pub production_consumable: bool,
    pub manufactured: bool,
    pub unit_group_id: Option<UnitGroupId>,
    pub reference_purchase_price: Option<Decimal>,
    pub reference_sale_price: Option<Decimal>,
    pub minimum_stock: Option<Decimal>,
    pub maximum_stock: Option<Decimal>,
    pub track_inventory: bool,
    pub allow_negative_stock: bool,
    pub tax_rate: Decimal,
    pub note: Option<String>,
}

impl Default for ProductAttributes {
    fn default() -> Self {
        Self {
            purchase_allowed: true,
            sales_allowed: true,
            production_consumable: false,
            manufactured: false,
            unit_group_id: None,
            reference_purchase_price: None,
            reference_sale_price: None,
            minimum_stock: None,
            maximum_stock: None,
            track_inventory: true,
            allow_negative_stock: false,
            tax_rate: Decimal::ZERO,
            note: None,
        }
    }
}

impl ProductAttributes {
    pub fn validate(&self) -> Result<(), DomainError> {
        validate_optional_non_negative("参考进价", self.reference_purchase_price)?;
        validate_optional_non_negative("参考售价", self.reference_sale_price)?;
        validate_optional_non_negative("最低库存", self.minimum_stock)?;
        validate_optional_non_negative("最高库存", self.maximum_stock)?;
        if let (Some(minimum), Some(maximum)) = (self.minimum_stock, self.maximum_stock)
            && minimum > maximum
        {
            return Err(DomainError::validation("最低库存不能大于最高库存"));
        }
        if !(Decimal::ZERO..=Decimal::ONE).contains(&self.tax_rate) {
            return Err(DomainError::validation("税率必须在 0 到 1 之间"));
        }
        validate_optional_length("商品备注", self.note.as_deref(), 500)?;
        Ok(())
    }

    pub fn normalized(mut self) -> Self {
        self.note = self
            .note
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        self
    }
}

/// 往来单位统一主档的财务与开票属性。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PartnerAttributes {
    pub address: Option<String>,
    pub taxpayer_type: Option<String>,
    pub tax_number: Option<String>,
    pub invoice_address: Option<String>,
    pub invoice_phone: Option<String>,
    pub bank_account: Option<String>,
    pub credit_limit: Option<Decimal>,
    pub payment_term_days: i32,
    pub region_id: Option<DictionaryEntryId>,
    pub note: Option<String>,
}

impl PartnerAttributes {
    pub fn validate(&self) -> Result<(), DomainError> {
        validate_optional_non_negative("信用额度", self.credit_limit)?;
        if !(0..=3650).contains(&self.payment_term_days) {
            return Err(DomainError::validation("账期必须在 0 到 3650 天之间"));
        }
        for (label, value, max) in [
            ("地址", self.address.as_deref(), 300),
            ("纳税人类型", self.taxpayer_type.as_deref(), 50),
            ("税号", self.tax_number.as_deref(), 50),
            ("开票地址", self.invoice_address.as_deref(), 300),
            ("开票电话", self.invoice_phone.as_deref(), 50),
            ("银行账号", self.bank_account.as_deref(), 100),
            ("往来单位备注", self.note.as_deref(), 500),
        ] {
            validate_optional_length(label, value, max)?;
        }
        Ok(())
    }

    pub fn normalized(mut self) -> Self {
        for value in [
            &mut self.address,
            &mut self.taxpayer_type,
            &mut self.tax_number,
            &mut self.invoice_address,
            &mut self.invoice_phone,
            &mut self.bank_account,
            &mut self.note,
        ] {
            normalize_optional(value);
        }
        self
    }
}

/// 仓库通用属性；负责人引用员工主档而不是登录用户。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WarehouseAttributes {
    pub warehouse_type: String,
    pub manager_id: Option<EmployeeId>,
    pub counts_for_availability: bool,
    pub note: Option<String>,
}

impl Default for WarehouseAttributes {
    fn default() -> Self {
        Self {
            warehouse_type: "normal".into(),
            manager_id: None,
            counts_for_availability: true,
            note: None,
        }
    }
}

impl WarehouseAttributes {
    pub fn validate(&self) -> Result<(), DomainError> {
        if !matches!(self.warehouse_type.as_str(), "normal") {
            return Err(DomainError::validation("通用版仓库属性目前仅支持普通仓"));
        }
        validate_optional_length("仓库备注", self.note.as_deref(), 500)?;
        Ok(())
    }

    pub fn normalized(mut self) -> Self {
        self.warehouse_type = self.warehouse_type.trim().to_ascii_lowercase();
        normalize_optional(&mut self.note);
        self
    }
}

fn validate_optional_non_negative(label: &str, value: Option<Decimal>) -> Result<(), DomainError> {
    if value.is_some_and(|value| value < Decimal::ZERO) {
        return Err(DomainError::validation(format!("{label}不能小于 0")));
    }
    Ok(())
}

fn validate_optional_length(
    label: &str,
    value: Option<&str>,
    max: usize,
) -> Result<(), DomainError> {
    if value.is_some_and(|value| value.trim().chars().count() > max) {
        return Err(DomainError::validation(format!(
            "{label}长度不能超过 {max} 个字符"
        )));
    }
    Ok(())
}

fn normalize_optional(value: &mut Option<String>) {
    *value = value
        .take()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
}
