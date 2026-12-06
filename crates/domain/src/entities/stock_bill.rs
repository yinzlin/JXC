use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    DomainError, Money4, Price6, Qty4, SkuId, StockBillDetailId, StockBillId, TenantId, WarehouseId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StockBillType {
    PurchaseIn,
    SaleOut,
    MaterialOut,
    ProduceIn,
    ReturnIn,
    ReturnOut,
    Transfer,
    Check,
    Damage,
    OtherIn,
    OtherOut,
}

impl StockBillType {
    pub const ALL: [Self; 11] = [
        Self::PurchaseIn,
        Self::SaleOut,
        Self::MaterialOut,
        Self::ProduceIn,
        Self::ReturnIn,
        Self::ReturnOut,
        Self::Transfer,
        Self::Check,
        Self::Damage,
        Self::OtherIn,
        Self::OtherOut,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::PurchaseIn => "purchase_in",
            Self::SaleOut => "sale_out",
            Self::MaterialOut => "material_out",
            Self::ProduceIn => "produce_in",
            Self::ReturnIn => "return_in",
            Self::ReturnOut => "return_out",
            Self::Transfer => "transfer",
            Self::Check => "check",
            Self::Damage => "damage",
            Self::OtherIn => "other_in",
            Self::OtherOut => "other_out",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == value)
            .ok_or_else(|| DomainError::validation(format!("未知库存单据类型: {value}")))
    }

    pub fn direction(self) -> BillDirection {
        match self {
            Self::PurchaseIn | Self::ProduceIn | Self::ReturnIn | Self::OtherIn => {
                BillDirection::In
            }
            Self::SaleOut | Self::MaterialOut | Self::ReturnOut | Self::OtherOut => {
                BillDirection::Out
            }
            Self::Transfer | Self::Check | Self::Damage => BillDirection::Mixed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BillDirection {
    In,
    Out,
    Mixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StockBillStatus {
    Draft,
    Submitted,
    Approved,
    Executing,
    Closed,
    Void,
}

impl StockBillStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Submitted => "submitted",
            Self::Approved => "approved",
            Self::Executing => "executing",
            Self::Closed => "closed",
            Self::Void => "void",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "draft" => Some(Self::Draft),
            "submitted" => Some(Self::Submitted),
            "approved" => Some(Self::Approved),
            "executing" => Some(Self::Executing),
            "closed" => Some(Self::Closed),
            "void" => Some(Self::Void),
            _ => None,
        }
    }

    pub fn can_transition_to(self, target: Self) -> bool {
        use StockBillStatus::*;
        matches!(
            (self, target),
            (Draft, Submitted)
                | (Draft, Void)
                | (Submitted, Draft)
                | (Submitted, Approved)
                | (Submitted, Void)
                | (Approved, Executing)
                | (Approved, Closed)
                | (Approved, Submitted)
                | (Executing, Closed)
                | (Closed, Approved)
        )
    }

    pub fn transition(self, target: Self) -> Result<Self, DomainError> {
        if self.can_transition_to(target) {
            Ok(target)
        } else {
            Err(DomainError::InvalidState {
                actual: self.as_str().into(),
                expected: format!("不允许迁移到 {}", target.as_str()),
            })
        }
    }

    pub fn is_posted(self) -> bool {
        matches!(self, Self::Approved | Self::Executing | Self::Closed)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StockBillDetail {
    pub id: StockBillDetailId,
    pub tenant_id: TenantId,
    pub bill_id: StockBillId,
    pub line_no: i32,
    pub sku_id: SkuId,
    pub batch_no: String,
    pub expire_date: Option<chrono::NaiveDate>,
    pub quantity: Qty4,
    pub executed_quantity: Qty4,
    pub unit_price: Option<Price6>,
    pub amount: Option<Money4>,
    pub cost_price: Option<Price6>,
    pub cost_amount: Option<Money4>,
    pub source_detail_id: Option<String>,
    pub remark: Option<String>,
}

impl StockBillDetail {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tenant_id: TenantId,
        bill_id: StockBillId,
        line_no: i32,
        sku_id: SkuId,
        batch_no: Option<String>,
        quantity: Qty4,
        unit_price: Option<Price6>,
    ) -> Result<Self, DomainError> {
        if line_no <= 0 {
            return Err(DomainError::validation("单据行号必须大于 0"));
        }
        if quantity.raw() <= 0 {
            return Err(DomainError::validation("单据数量必须大于 0"));
        }
        if let Some(price) = unit_price {
            price.require_non_negative()?;
        }
        let amount = unit_price
            .map(|price| Money4::from_qty_and_price(quantity, price))
            .transpose()?;
        Ok(Self {
            id: StockBillDetailId::new(),
            tenant_id,
            bill_id,
            line_no,
            sku_id,
            batch_no: batch_no.unwrap_or_default(),
            expire_date: None,
            quantity,
            executed_quantity: Qty4::ZERO,
            unit_price,
            amount,
            cost_price: None,
            cost_amount: None,
            source_detail_id: None,
            remark: None,
        })
    }

    pub fn remaining_quantity(&self) -> Result<Qty4, DomainError> {
        self.quantity.checked_sub(self.executed_quantity)
    }

    pub fn record_execution(&mut self, quantity: Qty4) -> Result<(), DomainError> {
        if quantity.raw() <= 0 {
            return Err(DomainError::validation("执行数量必须大于 0"));
        }
        let new_executed = self.executed_quantity.checked_add(quantity)?;
        if new_executed > self.quantity {
            return Err(DomainError::validation("累计执行数量不能超过单据数量"));
        }
        self.executed_quantity = new_executed;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StockBill {
    pub id: StockBillId,
    pub tenant_id: TenantId,
    pub bill_type: StockBillType,
    pub bill_no: String,
    pub bill_date: DateTime<Utc>,
    pub partner_id: Option<crate::PartnerId>,
    pub warehouse_id: Option<WarehouseId>,
    pub target_warehouse_id: Option<WarehouseId>,
    pub transit_warehouse_id: Option<WarehouseId>,
    pub status: StockBillStatus,
    pub source_bill_id: Option<StockBillId>,
    pub source_doc_no: Option<String>,
    pub remark: Option<String>,
    pub reason: Option<String>,
    pub responsible_employee_id: Option<crate::EmployeeId>,
    pub version: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub details: Vec<StockBillDetail>,
}

impl StockBill {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tenant_id: TenantId,
        bill_type: StockBillType,
        bill_no: impl Into<String>,
        warehouse_id: Option<WarehouseId>,
        target_warehouse_id: Option<WarehouseId>,
        details: Vec<StockBillDetail>,
    ) -> Result<Self, DomainError> {
        let bill_no = bill_no.into().trim().to_string();
        if bill_no.is_empty() || bill_no.chars().count() > 64 {
            return Err(DomainError::validation("单据号长度必须为 1-64 个字符"));
        }
        if details.is_empty() {
            return Err(DomainError::validation("库存单据至少需要一条明细"));
        }
        let mut lines = std::collections::BTreeSet::new();
        if details.iter().any(|line| !lines.insert(line.line_no)) {
            return Err(DomainError::validation("单据行号不能重复"));
        }
        if bill_type == StockBillType::Transfer
            && (warehouse_id.is_none() || target_warehouse_id.is_none())
        {
            return Err(DomainError::validation("调拨单必须指定源仓库和目标仓库"));
        }
        if warehouse_id == target_warehouse_id && target_warehouse_id.is_some() {
            return Err(DomainError::validation("源仓库和目标仓库不能相同"));
        }
        let now = Utc::now();
        Ok(Self {
            id: StockBillId::new(),
            tenant_id,
            bill_type,
            bill_no,
            bill_date: now,
            partner_id: None,
            warehouse_id,
            target_warehouse_id,
            transit_warehouse_id: None,
            status: StockBillStatus::Draft,
            source_bill_id: None,
            source_doc_no: None,
            remark: None,
            reason: None,
            responsible_employee_id: None,
            version: 0,
            created_at: now,
            updated_at: now,
            details,
        })
    }

    pub fn transition(&mut self, target: StockBillStatus) -> Result<(), DomainError> {
        self.status = self.status.transition(target)?;
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn all_lines_executed(&self) -> bool {
        self.details
            .iter()
            .all(|line| line.executed_quantity == line.quantity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_status_transition_matches_the_approved_matrix() {
        use StockBillStatus::*;

        let statuses = [Draft, Submitted, Approved, Executing, Closed, Void];
        for from in statuses {
            for to in statuses {
                let allowed = matches!(
                    (from, to),
                    (Draft, Submitted)
                        | (Draft, Void)
                        | (Submitted, Draft)
                        | (Submitted, Approved)
                        | (Submitted, Void)
                        | (Approved, Executing)
                        | (Approved, Closed)
                        | (Approved, Submitted)
                        | (Executing, Closed)
                        | (Closed, Approved)
                );
                assert_eq!(
                    from.can_transition_to(to),
                    allowed,
                    "迁移 {from:?} -> {to:?} 的判定不符合状态矩阵"
                );
                assert_eq!(from.transition(to).is_ok(), allowed);
            }
        }

        // Posting states intentionally remain immutable once voided.
        assert!(!Void.is_posted());
        assert!(Approved.is_posted());
        assert!(Executing.is_posted());
        assert!(Closed.is_posted());
        assert!(!Draft.is_posted());
        assert!(!Submitted.is_posted());
    }

    #[test]
    fn execution_cannot_exceed_line_quantity() {
        let bill_id = StockBillId::new();
        let mut line = StockBillDetail::new(
            TenantId::new(),
            bill_id,
            1,
            SkuId::new(),
            None,
            Qty4::from_raw(100_000),
            None,
        )
        .unwrap();
        line.record_execution(Qty4::from_raw(60_000)).unwrap();
        assert_eq!(line.remaining_quantity().unwrap().raw(), 40_000);
        assert!(line.record_execution(Qty4::from_raw(40_001)).is_err());
        line.record_execution(Qty4::from_raw(40_000)).unwrap();
        assert_eq!(line.remaining_quantity().unwrap(), Qty4::ZERO);
    }
}
