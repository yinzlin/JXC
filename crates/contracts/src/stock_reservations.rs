use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateStockReservationRequest {
    pub warehouse_id: Uuid,
    pub sku_id: Uuid,
    #[serde(default)]
    pub batch_no: Option<String>,
    pub quantity: String,
    pub source_type: String,
    pub source_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChangeStockReservationRequest {
    /// Omit to release or consume all remaining quantity.
    pub quantity: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockReservationDto {
    pub id: Uuid,
    pub stock_id: Uuid,
    pub warehouse_id: Uuid,
    pub sku_id: Uuid,
    pub batch_no: String,
    pub source_type: String,
    pub source_id: String,
    pub quantity: String,
    pub remaining_quantity: String,
    pub status: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockReservationEventDto {
    pub id: Uuid,
    pub reservation_id: Uuid,
    pub operation: String,
    pub quantity: String,
    pub remaining_after: String,
    pub request_key: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
}
