use chrono::{DateTime, Utc};
use jxc_domain::FoodCapabilities;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SaveFoodProductProfileRequest {
    pub shelf_life_days: Option<i32>,
    #[serde(default)]
    pub capabilities: FoodCapabilities,
    pub storage_condition: Option<String>,
    pub origin: Option<String>,
    pub allergens: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FoodProductProfileDto {
    pub id: Uuid,
    pub product_id: Uuid,
    pub shelf_life_days: Option<i32>,
    pub capabilities: FoodCapabilities,
    pub storage_condition: Option<String>,
    pub origin: Option<String>,
    pub allergens: Option<String>,
    pub active: bool,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FoodCapabilityDto {
    pub code: String,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FoodExtensionStateDto {
    pub code: String,
    pub enabled: bool,
    pub profiles: Vec<FoodProductProfileDto>,
    pub capability_catalog: Vec<FoodCapabilityDto>,
}
