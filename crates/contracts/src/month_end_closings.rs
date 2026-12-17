use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CreateMonthEndClosingRequest {
    /// YYYY-MM
    pub period: String,
    pub warehouse_id: String,
    pub sku_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MonthEndClosingListQuery {
    pub period: Option<String>,
    pub warehouse_id: Option<String>,
    pub sku_id: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ChangeMonthEndClosingRequest {
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MonthEndAdjustmentDto {
    pub cost_flow_id: String,
    pub quantity: String,
    pub provisional_unit_cost: String,
    pub provisional_amount: String,
    pub final_unit_cost: String,
    pub final_amount: String,
    pub adjustment_amount: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MonthEndClosingDto {
    pub id: String,
    pub period: String,
    pub warehouse_id: String,
    pub sku_id: String,
    pub status: String,
    pub opening_quantity: String,
    pub opening_amount: String,
    pub receipt_quantity: String,
    pub receipt_amount: String,
    pub available_quantity: String,
    pub available_amount: String,
    pub final_average_cost: String,
    pub issue_quantity: String,
    pub provisional_issue_amount: String,
    pub final_issue_amount: String,
    pub ending_quantity: String,
    pub ending_amount_before: String,
    pub ending_amount_after: String,
    pub inventory_adjustment_amount: String,
    pub lines: Vec<MonthEndAdjustmentDto>,
    pub calculated_by: String,
    pub calculated_at: String,
    pub reviewed_by: Option<String>,
    pub reviewed_at: Option<String>,
    pub locked_by: Option<String>,
    pub locked_at: Option<String>,
    pub reopened_by: Option<String>,
    pub reopened_at: Option<String>,
    pub reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}
