use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 一次巡检的摘要：对账核心指标 + 是否平衡。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReconciliationRunDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub balanced: bool,
    pub stocks_scanned: i64,
    pub flows_scanned: i64,
    pub cost_flows_scanned: i64,
    pub issues_total: i64,
    pub quantity_issues: i64,
    pub cost_issues: i64,
    pub flow_balance_issues: i64,
    pub orphan_flow_issues: i64,
    pub truncated: bool,
    pub scanned_at: DateTime<Utc>,
}

/// 巡检发现的一条差异告警，定位到仓库/SKU/批次/来源单据。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReconciliationAlertDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub run_id: Uuid,
    pub kind: String,
    pub warehouse_id: Uuid,
    pub sku_id: Uuid,
    pub sku_code: String,
    pub sku_name: String,
    pub batch_no: String,
    pub stock_id: Option<Uuid>,
    pub flow_id: Option<Uuid>,
    pub reference_type: Option<String>,
    pub reference_id: Option<String>,
    pub expected: String,
    pub actual: String,
    pub difference: String,
    pub message: String,
    pub resolved: bool,
    pub resolved_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ReconciliationRunQuery {
    pub balanced: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ReconciliationAlertQuery {
    pub kind: Option<String>,
    pub resolved: Option<bool>,
    pub warehouse_id: Option<Uuid>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ResolveReconciliationAlertRequest {
    pub reason: String,
}
