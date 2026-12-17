use async_trait::async_trait;

use jxc_domain::{
    DomainError, Money4, Price6, Qty4, SkuId, StockBillDetailId, StockBillId, TenantId, WarehouseId,
};

use crate::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerDirection {
    In,
    Out,
    /// Cost adjustment only — quantity stays the same, avg_cost / total_amount
    /// change directly to target values carried on the detail. No quantity
    /// movement is performed; stock_flows.qty and stock_cost_flows.qty are zero.
    Adjust,
}

impl LedgerDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Out => "out",
            Self::Adjust => "adjust",
        }
    }
}

#[derive(Debug, Clone)]
pub struct LedgerEntry {
    pub tenant_id: TenantId,
    pub warehouse_id: WarehouseId,
    pub sku_id: SkuId,
    pub batch_no: String,
    pub expire_date: Option<chrono::NaiveDate>,
    pub direction: LedgerDirection,
    pub movement_type: String,
    pub quantity: Qty4,
    /// Actual transaction unit price for receipts. Ignored for normal issues,
    /// whose cost comes from the current warehouse average.
    pub unit_cost: Price6,
    /// Explicit source cost for purchase returns and other documented cost
    /// reversals. `None` means normal moving-average issue valuation.
    pub cost_override: Option<Price6>,
    /// Cost layer to consume when the valuation method is `specific`. A
    /// specific-costing issue fails closed when this is absent or depleted.
    /// Ignored by the moving-average and FIFO engines.
    pub cost_layer_id: Option<uuid::Uuid>,
    pub allow_negative_stock: bool,
    /// Authorized override letting an issue move an expired batch. The bill
    /// execution path must record a reason and an audit entry when set.
    pub expired_release: bool,
    /// For reservation consumption: release this much of `reserved_qty` in the
    /// same transaction before checking available quantity and posting issue.
    pub released_reserved_quantity: Qty4,
    pub reference_type: String,
    pub reference_id: String,
    /// Optional unified stock-bill traceability. Reservation/adjustment entries
    /// leave these empty because their source is not a stock bill detail.
    pub bill_id: Option<StockBillId>,
    pub bill_detail_id: Option<StockBillDetailId>,
    /// Non-empty idempotency discriminator within the source document, e.g.
    /// bill detail ID or adjustment ID.
    pub source_line_key: String,
    pub request_key: String,
    pub occurred_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone)]
pub struct LedgerCostMovement {
    pub quantity: Qty4,
    pub unit_cost: Price6,
    pub cost_layer_id: Option<uuid::Uuid>,
}

#[derive(Debug, Clone)]
pub struct LedgerResult {
    pub stock_id: jxc_domain::StockId,
    pub quantity_after: Qty4,
    pub amount_after: Money4,
    pub avg_cost_after: Price6,
    pub cost_amount: Money4,
    pub cost_unit_price: Price6,
    /// One row per cost flow written by this posting. A layered issue produces
    /// one row per consumed layer, in consumption order; other paths produce a
    /// single row. Replays carry no movements because they write no new flows.
    pub cost_movements: Vec<LedgerCostMovement>,
    pub replayed: bool,
    /// References the exact stock_flow row produced by this posting; filled
    /// by the SQLite/PG ledger implementations. Optional so callers that do
    /// not need it (or pure replay paths) keep constructing the result unchanged.
    pub stock_flow_id: Option<jxc_domain::StockFlowId>,
    pub stock_cost_flow_id: Option<jxc_domain::StockCostFlowId>,
}

#[async_trait]
pub trait StockLedger: Send + Sync {
    /// Executes one entry in a short serializable write transaction. Replaying
    /// the same source returns the original result without adding flows.
    async fn post(&self, entry: &LedgerEntry) -> Result<LedgerResult, AppError>;

    /// Posts a zero-quantity month-end cost adjustment using the monthly
    /// weighted-average engine regardless of the bill-date method selection.
    /// The entry's `reference_id` must be a valid month-end closing ID.
    async fn post_month_end_adjustment(
        &self,
        entry: &LedgerEntry,
    ) -> Result<LedgerResult, AppError>;
}

pub fn validate_entry(entry: &LedgerEntry) -> Result<(), AppError> {
    // A cost adjustment intentionally posts qty=0 while replacing the target
    // average cost; every other direction must move a positive quantity.
    let is_adjust = entry.direction == LedgerDirection::Adjust;
    if entry.quantity.raw() < 0 || (entry.quantity.raw() == 0 && !is_adjust) {
        return Err(AppError::from(DomainError::validation(
            "库存记账数量必须大于 0",
        )));
    }
    if entry.released_reserved_quantity.raw() < 0
        || entry.released_reserved_quantity > entry.quantity
        || (entry.direction == LedgerDirection::In && entry.released_reserved_quantity.raw() != 0)
    {
        return Err(AppError::validation(
            "预占释放量必须非负且不超过本次出库量，入库不能释放预占",
        ));
    }
    if entry.batch_no.chars().count() > 64 {
        return Err(AppError::from(DomainError::validation(
            "批次号不能超过 64 个字符",
        )));
    }
    for (value, label) in [
        (&entry.reference_type, "来源类型"),
        (&entry.reference_id, "来源单号"),
        (&entry.source_line_key, "来源行"),
        (&entry.request_key, "请求幂等键"),
    ] {
        if value.trim().is_empty() {
            return Err(AppError::from(DomainError::validation(format!(
                "{label}不能为空"
            ))));
        }
    }
    if let Some(date) = entry.expire_date
        && date < entry.occurred_at.date_naive()
        && entry.direction == LedgerDirection::In
    {
        return Err(AppError::from(DomainError::validation(
            "入库批次效期不能早于入库日期",
        )));
    }
    Ok(())
}
