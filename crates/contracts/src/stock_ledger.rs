use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockBalanceV2Dto {
    pub id: Uuid,
    pub warehouse_id: Uuid,
    pub sku_id: Uuid,
    pub batch_no: String,
    pub expire_date: Option<chrono::NaiveDate>,
    pub quantity: String,
    pub reserved_quantity: String,
    pub available_quantity: String,
    pub average_cost: String,
    pub total_amount: String,
    pub version: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockFlowV2Dto {
    pub id: Uuid,
    pub warehouse_id: Uuid,
    pub sku_id: Uuid,
    pub batch_no: String,
    pub direction: String,
    pub movement_type: String,
    pub quantity: String,
    pub quantity_after: String,
    pub reference_type: String,
    pub reference_id: String,
    pub occurred_at: chrono::DateTime<chrono::Utc>,
}
