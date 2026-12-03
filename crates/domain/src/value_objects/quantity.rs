use rust_decimal::Decimal;
use rust_decimal::prelude::RoundingStrategy;
use serde::{Deserialize, Serialize};

use crate::{DomainError, ProductUnitId};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UnitSnapshot {
    pub unit_id: Option<ProductUnitId>,
    pub name: String,
    pub factor: Decimal,
}

impl UnitSnapshot {
    pub fn legacy(name: impl Into<String>) -> Self {
        Self {
            unit_id: None,
            name: name.into(),
            factor: Decimal::ONE,
        }
    }

    pub fn convert(&self, input_quantity: Decimal) -> Result<Decimal, DomainError> {
        validate_input_quantity(input_quantity)?;
        validate_unit_factor(self.factor)?;
        let base_quantity = input_quantity
            .checked_mul(self.factor)
            .ok_or_else(|| DomainError::validation("换算后基准数量超出范围"))?
            .round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero);
        validate_base_quantity(base_quantity)?;
        Ok(base_quantity)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StockQuantity {
    pub input_quantity: Decimal,
    pub base_quantity: Decimal,
    pub unit: UnitSnapshot,
}

impl StockQuantity {
    pub fn new(input_quantity: Decimal, unit: UnitSnapshot) -> Result<Self, DomainError> {
        Ok(Self {
            input_quantity,
            base_quantity: unit.convert(input_quantity)?,
            unit,
        })
    }
}

pub fn validate_input_quantity(value: Decimal) -> Result<(), DomainError> {
    validate_decimal(value, 6, 14, "输入数量")
}

pub fn validate_unit_factor(value: Decimal) -> Result<(), DomainError> {
    if value <= Decimal::ZERO {
        return Err(DomainError::validation("单位换算率必须大于 0"));
    }
    validate_decimal(value, 8, 12, "单位换算率")
}

pub fn validate_base_quantity(value: Decimal) -> Result<(), DomainError> {
    validate_decimal(value, 4, 14, "基准数量")
}

fn validate_decimal(
    value: Decimal,
    scale: u32,
    integer_digits: i64,
    label: &str,
) -> Result<(), DomainError> {
    let limit = Decimal::new(10_i64.pow(integer_digits as u32), 0);
    if value.abs() >= limit {
        return Err(DomainError::validation(format!(
            "{label} 超出 NUMERIC 精度范围"
        )));
    }
    if value.scale() > scale {
        return Err(DomainError::validation(format!(
            "{label} 最多支持 {scale} 位小数"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::prelude::FromPrimitive;

    #[test]
    fn converts_and_rounds_base_quantity() {
        let unit = UnitSnapshot {
            unit_id: None,
            name: "箱".into(),
            factor: Decimal::new(125, 2),
        };
        assert_eq!(
            unit.convert(Decimal::new(10005, 3)).unwrap(),
            Decimal::new(125063, 4)
        );
    }

    #[test]
    fn rejects_precision_overflow() {
        assert!(validate_input_quantity(Decimal::from_f64(0.0000001).unwrap()).is_err());
        assert!(validate_unit_factor(Decimal::ZERO).is_err());
    }
}
