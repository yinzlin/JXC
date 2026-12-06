//! Exact fixed-point values used by inventory, pricing and accounting.
//!
//! The raw integer is the only representation used in arithmetic and database
//! storage. `Decimal` is an import/display boundary, never an intermediate
//! floating-point calculation. JSON numbers with a fractional component are
//! rejected; clients must send decimal strings.

use std::{fmt, str::FromStr};

use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as DeError};

use crate::DomainError;

pub const QTY_SCALE: u32 = 4;
pub const MONEY_SCALE: u32 = 4;
pub const PRICE_SCALE: u32 = 6;
pub const RATE_SCALE: u32 = 6;

fn decimal_to_raw(value: Decimal, scale: u32, label: &str) -> Result<i64, DomainError> {
    let factor = Decimal::from(10_i64.pow(scale));
    let scaled = value
        .checked_mul(factor)
        .ok_or_else(|| DomainError::validation(format!("{label}超出定点数范围")))?;
    if scaled.fract() != Decimal::ZERO {
        return Err(DomainError::validation(format!(
            "{label}最多支持 {scale} 位小数；超出精度的值必须先由调用方明确处理"
        )));
    }
    scaled
        .to_i64()
        .ok_or_else(|| DomainError::validation(format!("{label}超出 i64 定点存储范围")))
}

fn raw_to_decimal(raw: i64, scale: u32) -> Decimal {
    Decimal::new(raw, scale)
}

fn rounded_div(numerator: i128, denominator: i128) -> Option<i128> {
    if denominator <= 0 {
        return None;
    }
    let quotient = numerator.checked_div(denominator)?;
    let remainder = numerator.checked_rem(denominator)?;
    if remainder == 0 {
        return Some(quotient);
    }
    let twice_remainder = remainder.checked_abs()?.checked_mul(2)?;
    if twice_remainder < denominator {
        return Some(quotient);
    }
    if numerator >= 0 {
        quotient.checked_add(1)
    } else {
        quotient.checked_sub(1)
    }
}

macro_rules! fixed_type {
    ($name:ident, $scale:expr, $label:expr) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
        pub struct $name(i64);

        impl $name {
            pub const SCALE: u32 = $scale;
            pub const ZERO: Self = Self(0);

            pub const fn from_raw(raw: i64) -> Self {
                Self(raw)
            }

            pub const fn raw(self) -> i64 {
                self.0
            }

            pub fn from_decimal(value: Decimal) -> Result<Self, DomainError> {
                decimal_to_raw(value, $scale, $label).map(Self)
            }

            pub fn to_decimal(self) -> Decimal {
                raw_to_decimal(self.0, $scale)
            }

            pub fn checked_add(self, other: Self) -> Result<Self, DomainError> {
                self.0
                    .checked_add(other.0)
                    .map(Self)
                    .ok_or_else(|| DomainError::validation(concat!($label, "加法溢出")))
            }

            pub fn checked_sub(self, other: Self) -> Result<Self, DomainError> {
                self.0
                    .checked_sub(other.0)
                    .map(Self)
                    .ok_or_else(|| DomainError::validation(concat!($label, "减法溢出")))
            }

            pub fn is_zero(self) -> bool {
                self.0 == 0
            }

            pub fn is_negative(self) -> bool {
                self.0 < 0
            }

            pub fn require_non_negative(self) -> Result<Self, DomainError> {
                if self.0 < 0 {
                    Err(DomainError::validation(concat!($label, "不能小于 0")))
                } else {
                    Ok(self)
                }
            }

            pub fn sum<I>(values: I) -> Result<Self, DomainError>
            where
                I: IntoIterator<Item = Self>,
            {
                let mut total: i128 = 0;
                for value in values {
                    total += i128::from(value.0);
                }
                let raw = i64::try_from(total).map_err(|_| {
                    DomainError::validation(concat!($label, "汇总结果超出 i64 范围"))
                })?;
                Ok(Self(raw))
            }
        }

        impl FromStr for $name {
            type Err = DomainError;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                let decimal = Decimal::from_str_exact(value.trim()).map_err(|_| {
                    DomainError::validation(format!(concat!($label, "格式无效: {}"), value))
                })?;
                Self::from_decimal(decimal)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(formatter, "{}", self.to_decimal())
            }
        }

        impl Serialize for $name {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer,
            {
                serializer.serialize_str(&self.to_decimal().to_string())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>,
            {
                struct FixedVisitor;

                impl serde::de::Visitor<'_> for FixedVisitor {
                    type Value = Decimal;

                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        formatter.write_str(concat!($label, "的十进制字符串或整数"))
                    }

                    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
                    where
                        E: DeError,
                    {
                        Decimal::from_str_exact(value.trim())
                            .map_err(|_| E::custom(format!(concat!($label, "格式无效: {}"), value)))
                    }

                    fn visit_string<E>(self, value: String) -> Result<Self::Value, E>
                    where
                        E: DeError,
                    {
                        self.visit_str(&value)
                    }

                    fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E>
                    where
                        E: DeError,
                    {
                        Ok(Decimal::from(value))
                    }

                    fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E>
                    where
                        E: DeError,
                    {
                        Decimal::try_from(value).map_err(|_| E::custom(concat!($label, "超出范围")))
                    }

                    fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E>
                    where
                        E: DeError,
                    {
                        Err(E::custom(concat!(
                            $label,
                            "禁止使用 JSON 浮点数，请改为十进制字符串"
                        )))
                    }
                }

                let decimal = deserializer.deserialize_any(FixedVisitor)?;
                Self::from_decimal(decimal).map_err(D::Error::custom)
            }
        }
    };
}

fixed_type!(Qty4, QTY_SCALE, "数量");
fixed_type!(Money4, MONEY_SCALE, "金额");
fixed_type!(Price6, PRICE_SCALE, "单价");
fixed_type!(Rate6, RATE_SCALE, "换算率");

impl Qty4 {
    /// `input × rate = base quantity`; both quantities use four decimal places.
    pub fn convert_by(self, rate: Rate6) -> Result<Self, DomainError> {
        rate.require_non_negative()?;
        if rate.raw() == 0 {
            return Err(DomainError::validation("换算率必须大于 0"));
        }
        let numerator = i128::from(self.raw()) * i128::from(rate.raw());
        let raw = rounded_div(numerator, i128::from(Rate6::SCALE_FACTOR))
            .and_then(|value| i64::try_from(value).ok())
            .ok_or_else(|| DomainError::validation("换算后的基准数量超出范围"))?;
        Ok(Self(raw))
    }
}

impl Rate6 {
    const SCALE_FACTOR: i64 = 1_000_000;
}

impl Money4 {
    /// Amount = quantity(4dp) × price(6dp), rounded to four decimal places.
    pub fn from_qty_and_price(quantity: Qty4, price: Price6) -> Result<Self, DomainError> {
        let numerator = i128::from(quantity.raw()) * i128::from(price.raw());
        let raw = rounded_div(numerator, i128::from(Price6::SCALE_FACTOR))
            .and_then(|value| i64::try_from(value).ok())
            .ok_or_else(|| DomainError::validation("数量乘单价后的金额超出范围"))?;
        Ok(Self(raw))
    }
}

impl Price6 {
    /// Unit cost = amount(4dp) / quantity(4dp), rounded to six decimal places.
    pub fn from_amount_and_qty(amount: Money4, quantity: Qty4) -> Result<Self, DomainError> {
        if quantity.raw() == 0 {
            return Err(DomainError::validation("数量为零时不能计算单位成本"));
        }
        let numerator = i128::from(amount.raw()) * i128::from(Price6::SCALE_FACTOR);
        let denominator = i128::from(quantity.raw());
        let raw = rounded_div(numerator, denominator)
            .and_then(|value| i64::try_from(value).ok())
            .ok_or_else(|| DomainError::validation("单位成本超出范围"))?;
        Ok(Self(raw))
    }

    const SCALE_FACTOR: i64 = 1_000_000;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(value: &str) -> Decimal {
        Decimal::from_str_exact(value).unwrap()
    }

    #[test]
    fn exact_addition_avoids_binary_floating_point() {
        let total = Qty4::from_decimal(dec("0.1"))
            .unwrap()
            .checked_add(Qty4::from_decimal(dec("0.2")).unwrap())
            .unwrap();
        assert_eq!(total, Qty4::from_raw(3_000));
        assert_eq!(total.to_string(), "0.3000");
    }

    #[test]
    fn rejects_extra_precision_but_accepts_insignificant_trailing_zeroes() {
        assert!(Money4::from_decimal(dec("0.00001")).is_err());
        assert_eq!(
            Money4::from_decimal(dec("1.23000000")).unwrap(),
            Money4::from_raw(12_300)
        );
        assert!(Price6::from_decimal(dec("0.0000001")).is_err());
    }

    #[test]
    fn converts_units_and_multiplies_money_exactly() {
        let quantity = Qty4::from_decimal(dec("2")).unwrap();
        let rate = Rate6::from_decimal(dec("1.5")).unwrap();
        assert_eq!(
            quantity.convert_by(rate).unwrap(),
            Qty4::from_decimal(dec("3")).unwrap()
        );

        let price = Price6::from_decimal(dec("1.234567")).unwrap();
        let amount = Money4::from_qty_and_price(Qty4::from_raw(30_000), price).unwrap();
        assert_eq!(amount, Money4::from_decimal(dec("3.7037")).unwrap());
    }

    #[test]
    fn rounds_half_away_from_zero_and_calculates_unit_cost() {
        let amount = Money4::from_qty_and_price(
            Qty4::from_decimal(dec("1")).unwrap(),
            Price6::from_decimal(dec("0.00005")).unwrap(),
        )
        .unwrap();
        assert_eq!(amount, Money4::from_raw(1));

        let cost = Price6::from_amount_and_qty(
            Money4::from_decimal(dec("1.00")).unwrap(),
            Qty4::from_decimal(dec("3")).unwrap(),
        )
        .unwrap();
        assert_eq!(cost, Price6::from_decimal(dec("0.333333")).unwrap());
    }

    #[test]
    fn aggregation_uses_i128_and_rejects_final_overflow() {
        let values = [Money4::from_raw(i64::MAX), Money4::from_raw(1)];
        assert!(Money4::sum(values).is_err());
        assert_eq!(
            Money4::sum([Money4::from_raw(100), Money4::from_raw(200)]).unwrap(),
            Money4::from_raw(300)
        );
    }

    #[test]
    fn serde_accepts_decimal_strings_and_rejects_json_floats() {
        let value: Qty4 = serde_json::from_str("\"12.5000\"").unwrap();
        assert_eq!(value, Qty4::from_raw(125_000));
        assert_eq!(serde_json::to_string(&value).unwrap(), "\"12.5000\"");
        assert!(serde_json::from_str::<Qty4>("12.5").is_err());
        assert_eq!(serde_json::from_str::<Qty4>("12").unwrap().raw(), 120_000);
    }

    #[test]
    fn uuid_generation_is_v7() {
        let first = crate::ProductId::new();
        let second = crate::ProductId::new();
        assert_eq!(first.0.get_version(), Some(uuid::Version::SortRand));
        let first_ms = first.0.get_timestamp().unwrap().to_unix().0;
        let second_ms = second.0.get_timestamp().unwrap().to_unix().0;
        assert!(second_ms >= first_ms);
    }
}
