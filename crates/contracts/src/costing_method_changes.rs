use serde::{Deserialize, Serialize};

fn default_change_kind() -> String {
    "request".to_string()
}

/// 提交计价方法变更申请。`change_kind=request` 需提供 target_method；
/// `change_kind=cancel` 需提供 sku_id 且忽略 target_method。`sku_id` 为空
/// 表示租户级基线变更。`effective_date` 按 YYYY-MM-DD。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RequestCostingMethodChange {
    #[serde(default = "default_change_kind")]
    pub change_kind: String,
    pub sku_id: Option<String>,
    pub target_method: Option<String>,
    pub effective_date: String,
    pub reason: String,
}

/// 审批或驳回。`approve=true` 表示批准，`false` 表示驳回。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DecideCostingMethodChange {
    pub approve: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CostingMethodChangeDto {
    pub id: String,
    pub change_kind: String,
    pub sku_id: Option<String>,
    pub target_method: Option<String>,
    pub effective_date: String,
    pub status: String,
    pub reason: String,
    pub requested_by: String,
    pub requested_at: String,
    pub decided_by: Option<String>,
    pub decided_at: Option<String>,
    pub decision_reason: Option<String>,
    pub created_at: String,
}
