use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StockReconciliationIssueKind {
    QuantityMismatch,
    CostMismatch,
    FlowBalanceMismatch,
    OrphanFlow,
}

impl StockReconciliationIssueKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::QuantityMismatch => "quantity_mismatch",
            Self::CostMismatch => "cost_mismatch",
            Self::FlowBalanceMismatch => "flow_balance_mismatch",
            Self::OrphanFlow => "orphan_flow",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StockReconciliationIssueDto {
    pub kind: String,
    pub warehouse_id: Uuid,
    pub sku_id: Uuid,
    pub sku_code: String,
    pub sku_name: String,
    pub batch_no: String,
    pub stock_id: Option<Uuid>,
    pub flow_id: Option<Uuid>,
    pub occurred_at: Option<DateTime<Utc>>,
    pub reference_type: Option<String>,
    pub reference_id: Option<String>,
    pub expected: String,
    pub actual: String,
    /// Current stored value minus the recomputed/expected value.
    pub difference: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StockReconciliationReportDto {
    pub balanced: bool,
    pub stocks_scanned: i64,
    pub flows_scanned: i64,
    pub cost_flows_scanned: i64,
    pub issues_total: i64,
    pub quantity_issues: i64,
    pub cost_issues: i64,
    pub flow_balance_issues: i64,
    pub orphan_flow_issues: i64,
    /// At most 200 rows; `issues_total` remains the full count.
    pub issues: Vec<StockReconciliationIssueDto>,
    pub truncated: bool,
    pub scanned_at: DateTime<Utc>,
}
