use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomDto {
    pub id: String,
    pub goods_id: String,
    pub version: String,
    pub is_default: bool,
    pub is_enabled: bool,
    pub status: String,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub remark: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomItemDto {
    pub id: String,
    pub bom_id: String,
    pub material_goods_id: String,
    pub quantity: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateBomRequest {
    pub goods_id: String,
    pub version: String,
    pub is_default: bool,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub remark: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateBomRequest {
    pub version: String,
    pub is_default: bool,
    pub is_enabled: bool,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub remark: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddBomItemRequest {
    pub material_goods_id: String,
    pub quantity: Decimal,
}
