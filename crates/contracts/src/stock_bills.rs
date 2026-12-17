use serde::{Deserialize, Serialize};
use uuid::Uuid;
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateStockBillRequest {
    pub bill_type: String,
    /// Optional business timestamp; backdated documents are subject to the
    /// accounting-period lock. Defaults to the current UTC time.
    pub bill_date: Option<chrono::DateTime<chrono::Utc>>,
    pub warehouse_id: Option<Uuid>,
    pub target_warehouse_id: Option<Uuid>,
    /// Set for an in-transit transfer; stock ships to this virtual warehouse
    /// first and moves to the target only on receipt.
    pub transit_warehouse_id: Option<Uuid>,
    pub partner_id: Option<Uuid>,
    pub source_bill_id: Option<Uuid>,
    pub source_doc_no: Option<String>,
    pub reason: Option<String>,
    pub responsible_employee_id: Option<Uuid>,
    pub remark: Option<String>,
    #[serde(default)]
    pub lines: Vec<CreateStockBillLineRequest>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateStockBillLineRequest {
    pub sku_id: Uuid,
    #[serde(default)]
    pub batch_no: Option<String>,
    /// Batch expiry date (`YYYY-MM-DD`); required for expiry-tracked goods
    /// when the industry extension enforces it.
    pub expire_date: Option<chrono::NaiveDate>,
    pub quantity: String,
    pub unit_price: Option<String>,
    /// Required for damage/loss and gain lines; ignored for ordinary bills.
    pub direction: Option<String>,
    /// Source bill detail UUID for return lines.
    pub source_detail_id: Option<Uuid>,
    pub remark: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecuteStockBillRequest {
    #[serde(default)]
    pub lines: Vec<ExecuteStockBillLineRequest>,
    /// Issue expired batches with an explicit authorization reason.
    #[serde(default)]
    pub release_expired: bool,
    pub release_reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReceiveTransitRequest {
    /// Empty receives the full remaining in-transit quantity.
    #[serde(default)]
    pub lines: Vec<ExecuteStockBillLineRequest>,
    /// Write off the unreceived difference as a transit shortage.
    #[serde(default)]
    pub shortage: bool,
    /// Authorized release for an expired batch leaving the transit warehouse.
    #[serde(default)]
    pub release_expired: bool,
    pub release_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecuteStockBillLineRequest {
    pub detail_id: Uuid,
    pub quantity: String,
    /// Explicit cost layer for specific costing; omitted for other methods.
    #[serde(default)]
    pub cost_layer_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockBillDto {
    pub id: Uuid,
    pub bill_type: String,
    pub bill_no: String,
    pub status: String,
    pub warehouse_id: Option<Uuid>,
    pub target_warehouse_id: Option<Uuid>,
    pub transit_warehouse_id: Option<Uuid>,
    pub source_bill_id: Option<Uuid>,
    pub legacy_order_id: Option<Uuid>,
    pub source_doc_no: Option<String>,
    pub reason: Option<String>,
    pub responsible_employee_id: Option<Uuid>,
    pub version: i64,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    pub details: Vec<StockBillDetailDto>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StockBillListQuery {
    pub bill_type: Option<String>,
    pub status: Option<String>,
    pub warehouse_id: Option<String>,
    pub sku_id: Option<String>,
    pub legacy_order_id: Option<String>,
    pub source_doc_no: Option<String>,
    /// Inclusive calendar date in UTC, formatted as YYYY-MM-DD.
    pub date_from: Option<String>,
    /// Inclusive calendar date in UTC, formatted as YYYY-MM-DD.
    pub date_to: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockBillListItemDto {
    pub id: Uuid,
    pub bill_type: String,
    pub bill_no: String,
    pub status: String,
    pub bill_date: chrono::DateTime<chrono::Utc>,
    pub warehouse_id: Option<Uuid>,
    pub target_warehouse_id: Option<Uuid>,
    pub transit_warehouse_id: Option<Uuid>,
    pub source_bill_id: Option<Uuid>,
    pub legacy_order_id: Option<Uuid>,
    pub source_doc_no: Option<String>,
    pub reason: Option<String>,
    pub responsible_employee_id: Option<Uuid>,
    pub version: i64,
    pub detail_count: i64,
    pub total_amount: String,
    pub total_cost_amount: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockBillDetailDto {
    pub id: Uuid,
    pub line_no: i32,
    pub sku_id: Uuid,
    pub batch_no: String,
    pub expire_date: Option<chrono::NaiveDate>,
    pub quantity: String,
    pub executed_quantity: String,
    pub counted_quantity: Option<String>,
    pub direction: Option<String>,
    pub source_detail_id: Option<String>,
    pub unit_price: Option<String>,
    pub amount: Option<String>,
    pub cost_price: Option<String>,
    pub cost_amount: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecountStockBillResponse {
    pub bill: StockBillDto,
    pub changes: Vec<RecountLineDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecountLineDto {
    pub detail_id: Uuid,
    pub line_no: i32,
    pub previous_quantity: String,
    pub current_quantity: String,
    pub expire_date: Option<chrono::NaiveDate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CountPolicyDto {
    pub freeze_mode: String,
    pub gain_cost_method: String,
}
