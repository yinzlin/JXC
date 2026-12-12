use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BindProductSkuRequest {
    pub product_id: Uuid,
    pub sku_id: Uuid,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnsureDefaultProductSkuRequest {
    pub product_id: Uuid,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProductSkuBindingDto {
    pub product_id: Uuid,
    pub sku_id: Uuid,
    pub created_at: chrono::DateTime<chrono::Utc>,
}
