use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockBalanceDto {
    pub warehouse_id: Uuid,
    pub product_id: Uuid,
    pub quantity: Decimal,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockMovementDto {
    pub id: Uuid,
    pub warehouse_id: Uuid,
    pub product_id: Uuid,
    pub movement_type: String,
    pub quantity: Decimal,
    pub input_quantity: Decimal,
    pub unit_id: Option<Uuid>,
    pub unit_name_snapshot: String,
    pub unit_factor: Decimal,
    pub balance_after: Decimal,
    pub reference_type: String,
    pub reference_id: String,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdjustStockRequest {
    pub warehouse_id: Uuid,
    pub product_id: Uuid,
    /// 正数表示入库，负数表示出库。
    pub quantity: Decimal,
    #[serde(default)]
    pub unit_id: Option<Uuid>,
    pub note: Option<String>,
}
