use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::{DomainError, ProductBarcodeId, ProductId, TenantId};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BarcodeType {
    Ean13,
    Ean8,
    UpcA,
    ScalePlu,
    Supplier,
    Case,
}

impl BarcodeType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ean13 => "ean13",
            Self::Ean8 => "ean8",
            Self::UpcA => "upc_a",
            Self::ScalePlu => "scale_plu",
            Self::Supplier => "supplier",
            Self::Case => "case",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "ean13" => Ok(Self::Ean13),
            "ean8" => Ok(Self::Ean8),
            "upc_a" => Ok(Self::UpcA),
            "scale_plu" => Ok(Self::ScalePlu),
            "supplier" => Ok(Self::Supplier),
            "case" => Ok(Self::Case),
            _ => Err(DomainError::validation(
                "条码类型必须是 ean13、ean8、upc_a、scale_plu、supplier 或 case",
            )),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductBarcode {
    pub id: ProductBarcodeId,
    pub tenant_id: TenantId,
    pub product_id: ProductId,
    /// 旧商品绑定的默认 SKU；未建立绑定时为 None。
    pub sku_id: Option<crate::SkuId>,
    pub code_type: BarcodeType,
    pub code_value: String,
    pub is_primary: bool,
    pub active: bool,
    pub valid_from: Option<NaiveDate>,
    pub valid_to: Option<NaiveDate>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl ProductBarcode {
    pub fn new(
        tenant_id: TenantId,
        product_id: ProductId,
        code_type: BarcodeType,
        code_value: String,
    ) -> Result<Self, DomainError> {
        let code_value = normalize_barcode(code_type, &code_value)?;
        let now = Utc::now();
        Ok(Self {
            id: ProductBarcodeId::new(),
            tenant_id,
            product_id,
            sku_id: None,
            code_type,
            code_value,
            is_primary: false,
            active: true,
            valid_from: None,
            valid_to: None,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update(
        &mut self,
        code_type: BarcodeType,
        code_value: String,
        active: bool,
        is_primary: bool,
    ) -> Result<(), DomainError> {
        if is_primary && !active {
            return Err(DomainError::validation("主条码必须处于启用状态"));
        }
        self.code_value = normalize_barcode(code_type, &code_value)?;
        self.code_type = code_type;
        self.active = active;
        self.is_primary = is_primary;
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn set_validity(
        &mut self,
        valid_from: Option<NaiveDate>,
        valid_to: Option<NaiveDate>,
    ) -> Result<(), DomainError> {
        if let (Some(from), Some(to)) = (valid_from, valid_to) {
            if from > to {
                return Err(DomainError::validation("生效日期不能晚于失效日期"));
            }
        }
        self.valid_from = valid_from;
        self.valid_to = valid_to;
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn set_primary(&mut self, is_primary: bool) -> Result<(), DomainError> {
        if is_primary && !self.active {
            return Err(DomainError::validation("停用的条码不能设为主条码"));
        }
        self.is_primary = is_primary;
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn is_valid_on(&self, date: NaiveDate) -> bool {
        self.active
            && self.valid_from.is_none_or(|from| from <= date)
            && self.valid_to.is_none_or(|to| to >= date)
    }
}

/// 规范化条码：
/// - EAN-13 / EAN-8 / UPC-A：去掉空格与连字符，校验长度和 GTIN 校验位
/// - 称码：1-8 位数字
/// - 供应商编码 / 箱码：1-64 位字母数字及 - _，统一大写
pub fn normalize_barcode(code_type: BarcodeType, code_value: &str) -> Result<String, DomainError> {
    match code_type {
        BarcodeType::Ean13 | BarcodeType::Ean8 | BarcodeType::UpcA => {
            let normalized: String = code_value
                .chars()
                .filter(|ch| !ch.is_whitespace() && *ch != '-')
                .collect();
            let expected_len = match code_type {
                BarcodeType::Ean13 => 13,
                BarcodeType::Ean8 => 8,
                BarcodeType::UpcA => 12,
                _ => unreachable!(),
            };
            if normalized.len() != expected_len || !normalized.chars().all(|ch| ch.is_ascii_digit())
            {
                return Err(DomainError::validation(format!(
                    "{} 条码必须是 {expected_len} 位数字",
                    gtin_label(code_type)
                )));
            }
            if normalized.chars().all(|ch| ch == '0') {
                return Err(DomainError::validation(format!(
                    "{} 条码不能全为 0",
                    gtin_label(code_type)
                )));
            }
            if !gtin_check_digit_valid(&normalized) {
                return Err(DomainError::validation(format!(
                    "{} 条码校验位不正确",
                    gtin_label(code_type)
                )));
            }
            Ok(normalized)
        }
        BarcodeType::ScalePlu => {
            let normalized: String = code_value
                .chars()
                .filter(|ch| !ch.is_whitespace() && *ch != '-')
                .collect();
            if normalized.is_empty()
                || normalized.len() > 8
                || !normalized.chars().all(|ch| ch.is_ascii_digit())
            {
                return Err(DomainError::validation("称码必须是 1-8 位数字"));
            }
            Ok(normalized)
        }
        BarcodeType::Supplier | BarcodeType::Case => {
            let normalized: String = code_value
                .chars()
                .filter(|ch| !ch.is_whitespace())
                .flat_map(|ch| ch.to_uppercase())
                .collect();
            if normalized.is_empty()
                || normalized.len() > 64
                || !normalized
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
            {
                return Err(DomainError::validation(
                    "供应商编码/箱码必须是 1-64 位字母、数字、- 或 _",
                ));
            }
            Ok(normalized)
        }
    }
}

fn gtin_label(code_type: BarcodeType) -> &'static str {
    match code_type {
        BarcodeType::Ean13 => "EAN-13",
        BarcodeType::Ean8 => "EAN-8",
        BarcodeType::UpcA => "UPC-A",
        _ => "GTIN",
    }
}

/// 按从右往左 3/1 交替加权，适用于 EAN-13、EAN-8、UPC-A。
pub fn gtin_check_digit_valid(code: &str) -> bool {
    let digits: Vec<u32> = code.chars().filter_map(|ch| ch.to_digit(10)).collect();
    let Some((check, data)) = digits.split_last() else {
        return false;
    };
    let sum: u32 = data
        .iter()
        .rev()
        .enumerate()
        .map(|(index, digit)| if index % 2 == 0 { digit * 3 } else { *digit })
        .sum();
    let expected = (10 - sum % 10) % 10;
    *check == expected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_gtin_codes() {
        assert!(normalize_barcode(BarcodeType::Ean13, "6901234567892").is_ok());
        assert!(normalize_barcode(BarcodeType::Ean13, "690 1234-567892").is_ok());
        assert!(normalize_barcode(BarcodeType::Ean8, "96385074").is_ok());
        assert!(normalize_barcode(BarcodeType::UpcA, "036000291452").is_ok());
    }

    #[test]
    fn rejects_invalid_gtin_codes() {
        assert!(normalize_barcode(BarcodeType::Ean13, "6901234567890").is_err());
        assert!(normalize_barcode(BarcodeType::Ean13, "690123456789").is_err());
        assert!(normalize_barcode(BarcodeType::Ean13, "0000000000000").is_err());
        assert!(normalize_barcode(BarcodeType::Ean8, "96385075").is_err());
        assert!(normalize_barcode(BarcodeType::UpcA, "036000291453").is_err());
    }

    #[test]
    fn accepts_scale_plu_with_leading_zero() {
        assert_eq!(
            normalize_barcode(BarcodeType::ScalePlu, " 0042 ").unwrap(),
            "0042"
        );
        assert!(normalize_barcode(BarcodeType::ScalePlu, "123456789").is_err());
        assert!(normalize_barcode(BarcodeType::ScalePlu, "12A").is_err());
    }

    #[test]
    fn normalizes_supplier_and_case_codes_to_uppercase() {
        assert_eq!(
            normalize_barcode(BarcodeType::Supplier, " ab-001 ").unwrap(),
            "AB-001"
        );
        assert_eq!(
            normalize_barcode(BarcodeType::Case, "box_12").unwrap(),
            "BOX_12"
        );
        assert!(normalize_barcode(BarcodeType::Supplier, "A B/1").is_err());
    }

    #[test]
    fn validates_validity_range() {
        let mut barcode = ProductBarcode::new(
            TenantId::new(),
            ProductId::new(),
            BarcodeType::Ean13,
            "6901234567892".into(),
        )
        .unwrap();
        assert!(
            barcode
                .set_validity(
                    Some(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()),
                    Some(NaiveDate::from_ymd_opt(2025, 1, 1).unwrap())
                )
                .is_err()
        );
    }
}
