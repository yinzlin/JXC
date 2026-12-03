use std::collections::HashSet;

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{
    DomainError, OpeningBalanceId, OpeningInitializationId, PartnerId, PartnerRole, ProductId,
    TenantId, UserId, WarehouseId, validate_base_quantity,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum OpeningBalanceKind {
    Receivable,
    Payable,
    CustomerAdvance,
    SupplierAdvance,
}

impl OpeningBalanceKind {
    pub const ALL: [Self; 4] = [
        Self::Receivable,
        Self::Payable,
        Self::CustomerAdvance,
        Self::SupplierAdvance,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Receivable => "receivable",
            Self::Payable => "payable",
            Self::CustomerAdvance => "customer_advance",
            Self::SupplierAdvance => "supplier_advance",
        }
    }

    pub fn required_partner_role(self) -> PartnerRole {
        match self {
            Self::Receivable | Self::CustomerAdvance => PartnerRole::Customer,
            Self::Payable | Self::SupplierAdvance => PartnerRole::Supplier,
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == value)
            .ok_or_else(|| DomainError::validation("期初余额类型无效"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpeningStockLine {
    pub id: uuid::Uuid,
    pub warehouse_id: WarehouseId,
    pub product_id: ProductId,
    /// 数量统一使用商品基准单位，成本单价也按基准单位填写。
    pub quantity: Decimal,
    pub unit_cost: Decimal,
    pub note: Option<String>,
}

impl OpeningStockLine {
    pub fn new(
        warehouse_id: WarehouseId,
        product_id: ProductId,
        quantity: Decimal,
        unit_cost: Decimal,
        note: Option<String>,
    ) -> Result<Self, DomainError> {
        if quantity <= Decimal::ZERO {
            return Err(DomainError::validation("期初库存数量必须大于 0"));
        }
        validate_base_quantity(quantity)?;
        validate_money(unit_cost, "期初单位成本")?;
        let line = Self {
            id: uuid::Uuid::new_v4(),
            warehouse_id,
            product_id,
            quantity,
            unit_cost,
            note: normalize_note(note)?,
        };
        line.validate()?;
        Ok(line)
    }

    pub fn total_cost(&self) -> Result<Decimal, DomainError> {
        let total = self
            .quantity
            .checked_mul(self.unit_cost)
            .ok_or_else(|| DomainError::validation("期初库存成本金额超出范围"))?;
        validate_money(total, "期初库存成本金额")?;
        Ok(total)
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        if self.quantity <= Decimal::ZERO {
            return Err(DomainError::validation("期初库存数量必须大于 0"));
        }
        validate_base_quantity(self.quantity)?;
        validate_money(self.unit_cost, "期初单位成本")?;
        self.total_cost()?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpeningBalanceLine {
    pub id: OpeningBalanceId,
    pub kind: OpeningBalanceKind,
    pub partner_id: PartnerId,
    /// 金额为正向余额；应收/应付的方向由 kind 表达。
    pub amount: Decimal,
    pub note: Option<String>,
}

impl OpeningBalanceLine {
    pub fn new(
        kind: OpeningBalanceKind,
        partner_id: PartnerId,
        amount: Decimal,
        note: Option<String>,
    ) -> Result<Self, DomainError> {
        validate_money(amount, "期初余额金额")?;
        Ok(Self {
            id: OpeningBalanceId::new(),
            kind,
            partner_id,
            amount,
            note: normalize_note(note)?,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpeningInitialization {
    pub id: OpeningInitializationId,
    pub tenant_id: TenantId,
    pub initialization_date: NaiveDate,
    pub note: Option<String>,
    pub created_by: UserId,
    pub created_at: DateTime<Utc>,
    pub stock_lines: Vec<OpeningStockLine>,
    pub balance_lines: Vec<OpeningBalanceLine>,
}

impl OpeningInitialization {
    pub fn new(
        tenant_id: TenantId,
        initialization_date: NaiveDate,
        created_by: UserId,
        note: Option<String>,
        stock_lines: Vec<OpeningStockLine>,
        balance_lines: Vec<OpeningBalanceLine>,
    ) -> Result<Self, DomainError> {
        if initialization_date > Utc::now().date_naive() {
            return Err(DomainError::validation("期初日期不能晚于今天"));
        }
        if stock_lines.len() > 1000 {
            return Err(DomainError::validation("期初库存明细不能超过 1000 行"));
        }
        if balance_lines.len() > 2000 {
            return Err(DomainError::validation("期初余额明细不能超过 2000 行"));
        }
        let mut stock_keys = HashSet::new();
        for line in &stock_lines {
            line.validate()?;
            if !stock_keys.insert((line.warehouse_id, line.product_id)) {
                return Err(DomainError::validation(
                    "同一仓库和商品不能重复录入期初库存",
                ));
            }
        }
        let mut balance_keys = HashSet::new();
        for line in &balance_lines {
            validate_money(line.amount, "期初余额金额")?;
            if !balance_keys.insert((line.kind, line.partner_id)) {
                return Err(DomainError::validation(
                    "同一往来单位和余额方向不能重复录入期初余额",
                ));
            }
        }
        let now = Utc::now();
        Ok(Self {
            id: OpeningInitializationId::new(),
            tenant_id,
            initialization_date,
            note: normalize_note(note)?,
            created_by,
            created_at: now,
            stock_lines,
            balance_lines,
        })
    }
}

fn validate_money(value: Decimal, label: &str) -> Result<(), DomainError> {
    if value < Decimal::ZERO {
        return Err(DomainError::validation(format!("{label}不能小于 0")));
    }
    if value.scale() > 4 || value.abs() >= Decimal::new(10_i64.pow(14), 0) {
        return Err(DomainError::validation(format!(
            "{label}最多支持 4 位小数且不能超出 NUMERIC(18,4) 范围"
        )));
    }
    Ok(())
}

fn normalize_note(value: Option<String>) -> Result<Option<String>, DomainError> {
    let value = value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    if value
        .as_ref()
        .is_some_and(|value| value.chars().count() > 500)
    {
        return Err(DomainError::validation("备注不能超过 500 个字符"));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> (TenantId, UserId, WarehouseId, ProductId, PartnerId) {
        (
            TenantId::new(),
            UserId::new(),
            WarehouseId::new(),
            ProductId::new(),
            PartnerId::new(),
        )
    }

    #[test]
    fn rejects_duplicate_stock_and_balance_keys() {
        let (tenant, user, warehouse, product, partner) = ids();
        let stock = OpeningStockLine::new(
            warehouse,
            product,
            Decimal::from(10),
            Decimal::new(125, 2),
            None,
        )
        .unwrap();
        assert!(
            OpeningInitialization::new(
                tenant,
                Utc::now().date_naive(),
                user,
                None,
                vec![stock.clone(), stock],
                Vec::new(),
            )
            .is_err()
        );

        let balance = OpeningBalanceLine::new(
            OpeningBalanceKind::Receivable,
            partner,
            Decimal::from(100),
            None,
        )
        .unwrap();
        assert!(
            OpeningInitialization::new(
                tenant,
                Utc::now().date_naive(),
                user,
                None,
                Vec::new(),
                vec![balance.clone(), balance],
            )
            .is_err()
        );
    }

    #[test]
    fn validates_direction_amount_and_future_date() {
        let (tenant, user, _, _, partner) = ids();
        assert!(
            OpeningBalanceLine::new(
                OpeningBalanceKind::Payable,
                partner,
                Decimal::NEGATIVE_ONE,
                None,
            )
            .is_err()
        );
        assert!(
            OpeningInitialization::new(
                tenant,
                Utc::now().date_naive() + chrono::Duration::days(1),
                user,
                None,
                Vec::new(),
                Vec::new(),
            )
            .is_err()
        );
    }
}
