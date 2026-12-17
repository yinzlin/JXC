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
    /// Adjusts the cost (total_amount / avg_cost) of an existing SKU without
    /// moving any quantity. The detail carries the **target new avg_cost** in
    /// `unit_price`; its nominal quantity is used only for completion state
    /// and is ignored by the ledger.
    CostAdjust,
}

impl StockBillType {
    pub const ALL: [Self; 12] = [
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
        Self::CostAdjust,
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
            Self::CostAdjust => "cost_adjust",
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
            Self::CostAdjust => BillDirection::Adjust,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillDirection {
    In,
    Out,
    Mixed,
    /// Cost adjustment only — quantity stays the same, avg_cost / total_amount change.
    Adjust,
}

impl BillDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Out => "out",
            Self::Mixed => "mixed",
            Self::Adjust => "adjust",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "in" => Some(Self::In),
            "out" => Some(Self::Out),
            _ => None,
        }
    }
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
                // Reverse-execute reopens a fully/partially posted bill for
                // correction; the repository only allows it when no later
                // stock consumption depends on the original postings.
                | (Closed, Executing)
                | (Executing, Approved)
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
    /// Ordered/expected quantity. For count bills this is the frozen snapshot.
    pub quantity: Qty4,
    pub executed_quantity: Qty4,
    /// Physical count for check bills; execution derives the signed difference.
    pub counted_quantity: Option<Qty4>,
    /// Explicit direction for mixed damage/loss lines. `None` follows bill type.
    pub post_direction: Option<BillDirection>,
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
        Self::new_with_options(
            tenant_id, bill_id, line_no, sku_id, batch_no, quantity, unit_price, false,
        )
    }

    pub fn new_count_snapshot(
        tenant_id: TenantId,
        bill_id: StockBillId,
        line_no: i32,
        sku_id: SkuId,
        batch_no: Option<String>,
    ) -> Result<Self, DomainError> {
        Self::new_with_options(
            tenant_id,
            bill_id,
            line_no,
            sku_id,
            batch_no,
            Qty4::ZERO,
            None,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new_with_options(
        tenant_id: TenantId,
        bill_id: StockBillId,
        line_no: i32,
        sku_id: SkuId,
        batch_no: Option<String>,
        quantity: Qty4,
        unit_price: Option<Price6>,
        allow_zero_quantity: bool,
    ) -> Result<Self, DomainError> {
        if line_no <= 0 {
            return Err(DomainError::validation("单据行号必须大于 0"));
        }
        if quantity.raw() < 0 || (quantity.raw() == 0 && !allow_zero_quantity) {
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
            counted_quantity: None,
            post_direction: None,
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
        if quantity.raw() < 0 || (quantity.raw() == 0 && self.quantity.raw() > 0) {
            return Err(DomainError::validation("执行数量必须大于 0"));
        }
        if quantity.raw() == 0 {
            return Ok(());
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
    /// Legacy purchase/sales order UUID retained during the compatibility
    /// switch; distinct from `source_bill_id`, which references a v2 bill.
    pub legacy_order_id: Option<uuid::Uuid>,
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
            legacy_order_id: None,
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

    /// In-transit transfers must keep the transit warehouse distinct from
    /// both physical endpoints; checked at creation and before posting.
    pub fn validate_transit(&self) -> Result<(), DomainError> {
        if self.is_in_transit()
            && self.transit_warehouse_id.is_some_and(|transit| {
                Some(transit) == self.warehouse_id || Some(transit) == self.target_warehouse_id
            })
        {
            return Err(DomainError::validation("在途仓不能与源仓库或目标仓库相同"));
        }
        Ok(())
    }

    pub fn validate_operation_requirements(&self) -> Result<(), DomainError> {
        self.validate_transit()?;
        if self.bill_type == StockBillType::CostAdjust {
            if self.warehouse_id.is_none() {
                return Err(DomainError::validation("成本调整单必须指定仓库"));
            }
            if self.details.iter().any(|line| line.unit_price.is_none()) {
                return Err(DomainError::validation(
                    "成本调整明细必须在 unit_price 中给出目标新均价",
                ));
            }
        }
        if self.bill_type == StockBillType::Damage
            && (self.reason.as_deref().unwrap_or("").trim().is_empty()
                || self.responsible_employee_id.is_none())
        {
            return Err(DomainError::validation("报损报溢单必须填写原因和责任人"));
        }
        if matches!(
            self.bill_type,
            StockBillType::ReturnIn | StockBillType::ReturnOut
        ) && (self.source_bill_id.is_none()
            || self.details.iter().any(|line| {
                line.source_detail_id
                    .as_deref()
                    .is_none_or(|value| value.trim().is_empty())
            }))
        {
            return Err(DomainError::validation("退货单必须关联来源单和来源明细"));
        }
        Ok(())
    }

    pub fn transition(&mut self, target: StockBillStatus) -> Result<(), DomainError> {
        if matches!(
            target,
            StockBillStatus::Submitted | StockBillStatus::Approved
        ) {
            self.validate_operation_requirements()?;
        }
        self.status = self.status.transition(target)?;
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn all_lines_executed(&self) -> bool {
        self.details
            .iter()
            .all(|line| line.executed_quantity == line.quantity)
    }

    /// True when the transfer routes stock through a dedicated transit
    /// warehouse; such bills execute in two ledger stages (ship/receive).
    pub fn is_in_transit(&self) -> bool {
        self.bill_type == StockBillType::Transfer && self.transit_warehouse_id.is_some()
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
                        | (Closed, Executing)
                        | (Executing, Approved)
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

    #[test]
    fn transit_warehouse_must_differ_from_source_and_target() {
        let tenant = TenantId::new();
        let source = WarehouseId::new();
        let target = WarehouseId::new();
        let transit = WarehouseId::new();
        let detail = StockBillDetail::new(
            tenant,
            StockBillId::new(),
            1,
            SkuId::new(),
            None,
            Qty4::from_raw(1),
            None,
        )
        .unwrap();
        let mut bill = StockBill::new(
            tenant,
            StockBillType::Transfer,
            "SB-TRANSIT-DOMAIN",
            Some(source),
            Some(target),
            vec![detail],
        )
        .unwrap();
        bill.validate_transit().unwrap();
        bill.transit_warehouse_id = Some(transit);
        bill.validate_transit().unwrap();
        bill.transit_warehouse_id = Some(source);
        assert!(bill.validate_transit().is_err());
        bill.transit_warehouse_id = Some(target);
        assert!(bill.validate_transit().is_err());
    }
}
