use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderLineRequest {
    pub product_id: Uuid,
    pub quantity: Decimal,
    pub unit_price: Decimal,
    #[serde(default)]
    pub unit_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatePurchaseOrderRequest {
    pub supplier_id: Uuid,
    pub warehouse_id: Uuid,
    pub lines: Vec<OrderLineRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateSalesOrderRequest {
    pub customer_id: Uuid,
    pub warehouse_id: Uuid,
    pub lines: Vec<OrderLineRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PurchaseOrderLineDto {
    pub id: Uuid,
    pub product_id: Uuid,
    pub product_display_name: Option<String>,
    pub quantity: Decimal,
    pub received_quantity: Decimal,
    pub unit_price: Decimal,
    pub unit_id: Option<Uuid>,
    pub unit_name_snapshot: String,
    pub unit_factor: Decimal,
    pub base_quantity: Decimal,
    pub received_base_quantity: Decimal,
    /// Ordered input quantity minus cumulatively received input quantity.
    /// Retained after short-receipt closure as the permanent difference.
    pub remaining_quantity: Decimal,
    pub remaining_base_quantity: Decimal,
    pub partner_product_name: Option<String>,
    pub partner_product_code: Option<String>,
    #[serde(default)]
    pub price_source: Option<String>,
    #[serde(default)]
    pub price_list_id: Option<String>,
    #[serde(default)]
    pub price_list_code: Option<String>,
    #[serde(default)]
    pub price_list_name: Option<String>,
    #[serde(default)]
    pub price_rule: Option<String>,
    #[serde(default)]
    pub resolved_price: Option<Decimal>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SalesOrderLineDto {
    pub id: Uuid,
    pub product_id: Uuid,
    pub product_display_name: Option<String>,
    pub quantity: Decimal,
    pub shipped_quantity: Decimal,
    pub unit_price: Decimal,
    pub unit_id: Option<Uuid>,
    pub unit_name_snapshot: String,
    pub unit_factor: Decimal,
    pub base_quantity: Decimal,
    pub shipped_base_quantity: Decimal,
    pub partner_product_name: Option<String>,
    pub partner_product_code: Option<String>,
    #[serde(default)]
    pub price_source: Option<String>,
    #[serde(default)]
    pub price_list_id: Option<String>,
    #[serde(default)]
    pub price_list_code: Option<String>,
    #[serde(default)]
    pub price_list_name: Option<String>,
    #[serde(default)]
    pub price_rule: Option<String>,
    #[serde(default)]
    pub resolved_price: Option<Decimal>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PurchaseOrderDto {
    pub id: Uuid,
    pub order_no: String,
    pub supplier_id: Uuid,
    pub supplier_display_name: Option<String>,
    pub warehouse_id: Uuid,
    pub warehouse_display_name: Option<String>,
    pub status: String,
    pub lines: Vec<PurchaseOrderLineDto>,
    pub total_amount: Decimal,
    pub close_reason: Option<String>,
    pub closed_at: Option<DateTime<Utc>>,
    pub closed_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SalesOrderDto {
    pub id: Uuid,
    pub order_no: String,
    pub customer_id: Uuid,
    pub customer_display_name: Option<String>,
    pub warehouse_id: Uuid,
    pub warehouse_display_name: Option<String>,
    pub status: String,
    pub lines: Vec<SalesOrderLineDto>,
    pub total_amount: Decimal,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceiptLineRequest {
    pub line_id: Uuid,
    pub quantity: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceivePurchaseRequest {
    pub lines: Vec<ReceiptLineRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClosePurchaseShortRequest {
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShipmentLineRequest {
    pub line_id: Uuid,
    pub quantity: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShipSalesRequest {
    pub lines: Vec<ShipmentLineRequest>,
}
