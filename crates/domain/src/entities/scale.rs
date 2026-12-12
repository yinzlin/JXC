use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{
    DomainError, ProductId, ProductScaleCodeId, ScaleDeviceId, TenantId,
    entities::product_barcode::gtin_check_digit_valid,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScaleValueKind {
    Weight,
    Price,
}

impl ScaleValueKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Weight => "weight",
            Self::Price => "price",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "weight" => Ok(Self::Weight),
            "price" => Ok(Self::Price),
            _ => Err(DomainError::validation("数值类型必须是 weight 或 price")),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScaleRule {
    /// 条码前缀，可为空，只允许数字。
    pub prefix: String,
    /// PLU 位数。
    pub plu_length: u8,
    /// 条码中嵌入的是重量还是金额。
    pub value_kind: ScaleValueKind,
    /// 重量/金额的位数。
    pub value_digits: u8,
    /// 重量/金额的小数位。
    pub value_decimal_places: u8,
    /// 末位是否为 GTIN 校验位。
    pub check_digit: bool,
}

impl ScaleRule {
    pub fn validate(&self) -> Result<(), DomainError> {
        if self.prefix.len() > 8 || !self.prefix.chars().all(|ch| ch.is_ascii_digit()) {
            return Err(DomainError::validation("前缀必须是 0-8 位数字"));
        }
        if !(1..=8).contains(&self.plu_length) {
            return Err(DomainError::validation("PLU 位数必须是 1-8"));
        }
        if !(1..=8).contains(&self.value_digits) {
            return Err(DomainError::validation("重量/金额位数必须是 1-8"));
        }
        if self.value_decimal_places > 3 || self.value_decimal_places >= self.value_digits {
            return Err(DomainError::validation("小数位必须小于总位数且不超过 3"));
        }
        if self.total_length() > 32 {
            return Err(DomainError::validation("条码总长度不能超过 32 位"));
        }
        Ok(())
    }

    pub fn total_length(&self) -> usize {
        self.prefix.len()
            + usize::from(self.plu_length)
            + usize::from(self.value_digits)
            + usize::from(self.check_digit)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScaleDevice {
    pub id: ScaleDeviceId,
    pub tenant_id: TenantId,
    pub warehouse_id: Option<crate::WarehouseId>,
    pub code: String,
    pub name: String,
    pub rule: ScaleRule,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl ScaleDevice {
    pub fn new(
        tenant_id: TenantId,
        warehouse_id: Option<crate::WarehouseId>,
        code: String,
        name: String,
        rule: ScaleRule,
    ) -> Result<Self, DomainError> {
        rule.validate()?;
        let now = Utc::now();
        Ok(Self {
            id: ScaleDeviceId::new(),
            tenant_id,
            warehouse_id,
            code: normalize_device_code(&code)?,
            name: normalize_device_name(&name)?,
            rule,
            active: true,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update(
        &mut self,
        warehouse_id: Option<crate::WarehouseId>,
        code: String,
        name: String,
        rule: ScaleRule,
        active: bool,
    ) -> Result<(), DomainError> {
        rule.validate()?;
        self.warehouse_id = warehouse_id;
        self.code = normalize_device_code(&code)?;
        self.name = normalize_device_name(&name)?;
        self.rule = rule;
        self.active = active;
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn parse_barcode(&self, barcode: &str) -> Result<ParsedScaleBarcode, DomainError> {
        if !self.active {
            return Err(DomainError::validation("电子秤设备已停用"));
        }
        let raw: String = barcode.chars().filter(|ch| !ch.is_whitespace()).collect();
        if raw.len() != self.rule.total_length() || !raw.chars().all(|ch| ch.is_ascii_digit()) {
            return Err(DomainError::validation(format!(
                "条码长度或格式不正确，预期 {} 位数字",
                self.rule.total_length()
            )));
        }
        if !raw.starts_with(&self.rule.prefix) {
            return Err(DomainError::validation("条码前缀与设备规则不匹配"));
        }
        if self.rule.check_digit && !gtin_check_digit_valid(&raw) {
            return Err(DomainError::validation("秤条码校验位不正确"));
        }
        let body = &raw[self.rule.prefix.len()..];
        let plu_end = usize::from(self.rule.plu_length);
        let value_end = plu_end + usize::from(self.rule.value_digits);
        let plu = body[..plu_end].to_string();
        let value_digits = &body[plu_end..value_end];
        let value_int = value_digits
            .parse::<i64>()
            .map_err(|_| DomainError::validation("秤条码中的重量/金额无法解析"))?;
        Ok(ParsedScaleBarcode {
            plu,
            value_kind: self.rule.value_kind,
            value: Decimal::new(value_int, u32::from(self.rule.value_decimal_places)),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedScaleBarcode {
    pub plu: String,
    pub value_kind: ScaleValueKind,
    pub value: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductScaleCode {
    pub id: ProductScaleCodeId,
    pub tenant_id: TenantId,
    pub scale_device_id: ScaleDeviceId,
    pub product_id: ProductId,
    /// 旧商品已绑定默认 SKU 时指向新 SKU；未绑定前为空，继续使用 product_id。
    pub sku_id: Option<crate::SkuId>,
    pub plu: String,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl ProductScaleCode {
    pub fn new(
        tenant_id: TenantId,
        scale_device_id: ScaleDeviceId,
        product_id: ProductId,
        plu: String,
    ) -> Result<Self, DomainError> {
        let now = Utc::now();
        Ok(Self {
            id: ProductScaleCodeId::new(),
            tenant_id,
            scale_device_id,
            product_id,
            sku_id: None,
            plu: normalize_plu(&plu)?,
            active: true,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update(&mut self, plu: String, active: bool) -> Result<(), DomainError> {
        self.plu = normalize_plu(&plu)?;
        self.active = active;
        self.updated_at = Utc::now();
        Ok(())
    }
}

fn normalize_device_code(value: &str) -> Result<String, DomainError> {
    let code: String = value
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .flat_map(|ch| ch.to_uppercase())
        .collect();
    if code.is_empty()
        || code.len() > 32
        || !code
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(DomainError::validation(
            "设备编码必须是 1-32 位字母、数字、- 或 _",
        ));
    }
    Ok(code)
}

fn normalize_device_name(value: &str) -> Result<String, DomainError> {
    let name = value.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(DomainError::validation(
            "设备名称不能为空且不超过 64 个字符",
        ));
    }
    Ok(name.into())
}

fn normalize_plu(value: &str) -> Result<String, DomainError> {
    let plu: String = value.chars().filter(|ch| !ch.is_whitespace()).collect();
    if plu.is_empty() || plu.len() > 8 || !plu.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(DomainError::validation("PLU 必须是 1-8 位数字"));
    }
    Ok(plu)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> ScaleDevice {
        ScaleDevice::new(
            TenantId::new(),
            None,
            "S1".into(),
            "一号秤".into(),
            ScaleRule {
                prefix: "22".into(),
                plu_length: 5,
                value_kind: ScaleValueKind::Weight,
                value_digits: 6,
                value_decimal_places: 3,
                check_digit: true,
            },
        )
        .unwrap()
    }

    #[test]
    fn parses_weight_barcode() {
        // 22 + 00042 + 012345 + 校验位
        let body = "2200042012345";
        let check = (10
            - body
                .chars()
                .rev()
                .enumerate()
                .map(|(index, ch)| {
                    let digit = ch.to_digit(10).unwrap();
                    if index % 2 == 0 { digit * 3 } else { digit }
                })
                .sum::<u32>()
                % 10)
            % 10;
        let barcode = format!("{body}{check}");
        let parsed = device().parse_barcode(&barcode).unwrap();
        assert_eq!(parsed.plu, "00042");
        assert_eq!(parsed.value_kind, ScaleValueKind::Weight);
        assert_eq!(parsed.value, Decimal::new(12345, 3));
    }

    #[test]
    fn rejects_wrong_prefix_and_length() {
        let device = device();
        assert!(device.parse_barcode("23000420123450").is_err());
        assert!(device.parse_barcode("2200042012345").is_err());
    }
}
