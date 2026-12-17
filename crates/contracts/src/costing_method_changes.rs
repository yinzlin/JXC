use serde::{Deserialize, Serialize};

/// 提交计价方法变更申请。生效日期按 YYYY-MM-DD，目标方法使用设置词表
/// （moving_average/monthly_average/fifo/specific）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RequestCostingMethodChange {
    pub target_method: String,
    pub effective_date: String,
    pub reason: String,
}

/// 审批或被驳回。`approve=true` 表示批准，`false` 表示驳回。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DecideCostingMethodChange {
    pub approve: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CostingMethodChangeDto {
    pub id: String,
    pub target_method: String,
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
