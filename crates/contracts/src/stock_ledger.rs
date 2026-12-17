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

/// A still-open FIFO/specific costing layer. Quantities are the remaining
/// balance after unreversed issues, not the original receipt quantity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostLayerDto {
    pub id: Uuid,
    pub warehouse_id: Uuid,
    pub sku_id: Uuid,
    pub batch_no: String,
    pub quantity: String,
    pub unit_cost: String,
    pub amount: String,
    pub sequence: i64,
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

/// Immutable audit event for an authorized expired-batch release. Warehouse
/// visibility is derived from the referenced stock bill, not from the
/// free-form JSON payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpiredReleaseAuditDto {
    pub id: Uuid,
    pub bill_id: Uuid,
    pub bill_no: String,
    pub bill_type: String,
    pub stage: Option<String>,
    pub reason: String,
    pub operator_user_id: Option<Uuid>,
    pub operator_name: Option<String>,
    pub warehouse_id: Option<Uuid>,
    pub target_warehouse_id: Option<Uuid>,
    pub transit_warehouse_id: Option<Uuid>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}
