use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceStrategyDto {
    pub id: String,
    pub kind: String,
    pub product_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sku_id: Option<String>,
    pub product_name: Option<String>,
    pub product_sku: Option<String>,
    pub partner_id: Option<String>,
    pub partner_name: Option<String>,
    pub partner_role: Option<String>,
    pub price: String,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub remark: Option<String>,
    pub active: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatePriceStrategyRequest {
    pub kind: String,
    pub product_id: String,
    pub partner_id: Option<String>,
    pub partner_role: Option<String>,
    pub price: String,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub remark: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdatePriceStrategyRequest {
    pub price: String,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub remark: Option<String>,
    pub active: bool,
}
