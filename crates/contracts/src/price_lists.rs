use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceListDto {
    pub id: String,
    pub code: String,
    pub name: String,
    pub kind: String,
    pub partner_id: Option<String>,
    pub partner_role: Option<String>,
    pub channel: Option<String>,
    pub priority: i32,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub active: bool,
    pub remark: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceListItemDto {
    pub id: String,
    pub price_list_id: String,
    pub sku_id: String,
    pub price: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatePriceListRequest {
    pub code: String,
    pub name: String,
    pub kind: String,
    pub partner_id: Option<String>,
    pub partner_role: Option<String>,
    pub channel: Option<String>,
    pub priority: i32,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub remark: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdatePriceListRequest {
    pub name: String,
    pub partner_id: Option<String>,
    pub partner_role: Option<String>,
    pub channel: Option<String>,
    pub priority: i32,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub remark: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddPriceListItemRequest {
    pub sku_id: String,
    pub price: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvePriceRequest {
    pub kind: String,
    pub sku_id: String,
    pub partner_id: String,
    pub partner_role: String,
    pub channel: Option<String>,
    pub at: Option<String>,
    pub requested_price: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvePriceResponse {
    pub price: Decimal,
    pub source: String,
    pub price_list_id: Option<String>,
    pub price_list_code: Option<String>,
    pub price_list_name: Option<String>,
    pub priority: i32,
    pub rule: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceSnapshotDto {
    pub id: String,
    pub order_type: String,
    pub order_id: String,
    pub line_id: String,
    pub price_source: String,
    pub price_list_id: Option<String>,
    pub price_list_code: Option<String>,
    pub price_list_name: Option<String>,
    pub rule: Option<String>,
    pub resolved_price: Decimal,
    pub resolved_at: String,
}
