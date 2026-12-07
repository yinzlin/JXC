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

/// Batch stock approaching or already past its expiry date, filtered by the
/// caller's readable warehouses. `days_remaining` is negative when expired.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpiringStockV2Dto {
    pub stock_id: Uuid,
    pub warehouse_id: Uuid,
    pub sku_id: Uuid,
    pub batch_no: String,
    pub expire_date: chrono::NaiveDate,
    pub quantity: String,
    pub available_quantity: String,
    pub days_remaining: i64,
}
