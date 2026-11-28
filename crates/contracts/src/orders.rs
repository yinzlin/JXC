use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderLineRequest {
    pub product_id: Uuid,
    pub quantity: Decimal,
    pub unit_price: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatePurchaseOrderRequest {
    pub supplier_id: Uuid,
    pub warehouse_id: Uuid,
    pub lines: Vec<OrderLineRequest>,
    #[serde(default)]
    pub metadata: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateSalesOrderRequest {
    pub customer_id: Uuid,
    pub warehouse_id: Uuid,
    pub lines: Vec<OrderLineRequest>,
    #[serde(default)]
    pub metadata: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PurchaseOrderLineDto {
    pub id: Uuid,
    pub product_id: Uuid,
    pub quantity: Decimal,
    pub received_quantity: Decimal,
    pub unit_price: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SalesOrderLineDto {
    pub id: Uuid,
    pub product_id: Uuid,
    pub quantity: Decimal,
    pub shipped_quantity: Decimal,
    pub unit_price: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PurchaseOrderDto {
    pub id: Uuid,
    pub order_no: String,
    pub supplier_id: Uuid,
    pub warehouse_id: Uuid,
    pub status: String,
    pub lines: Vec<PurchaseOrderLineDto>,
    pub total_amount: Decimal,
    pub metadata: Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SalesOrderDto {
    pub id: Uuid,
    pub order_no: String,
    pub customer_id: Uuid,
    pub warehouse_id: Uuid,
    pub status: String,
    pub lines: Vec<SalesOrderLineDto>,
    pub total_amount: Decimal,
    pub metadata: Value,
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
pub struct ShipmentLineRequest {
    pub line_id: Uuid,
    pub quantity: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShipSalesRequest {
    pub lines: Vec<ShipmentLineRequest>,
}
