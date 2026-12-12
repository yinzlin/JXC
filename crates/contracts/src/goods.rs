use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateGoodsRequest {
    pub goods_code: String,
    pub name: String,
    pub spec_base: Option<String>,
    pub base_unit_id: Option<Uuid>,
    pub base_unit_name: String,
    pub category_id: Option<Uuid>,
    #[serde(default)]
    pub flags: GoodsFlagsDto,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct GoodsFlagsDto {
    pub has_batch: bool,
    pub has_expire: bool,
    pub has_serial_number: bool,
    pub is_service: bool,
    pub is_bom_root: bool,
    pub purchase_allowed: bool,
    pub sales_allowed: bool,
    pub production_consumable: bool,
    pub manufactured: bool,
    pub track_inventory: bool,
    pub allow_negative_stock: bool,
}

impl Default for GoodsFlagsDto {
    fn default() -> Self {
        Self {
            has_batch: false,
            has_expire: false,
            has_serial_number: false,
            is_service: false,
            is_bom_root: false,
            purchase_allowed: true,
            sales_allowed: true,
            production_consumable: false,
            manufactured: false,
            track_inventory: true,
            allow_negative_stock: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoodsDto {
    pub id: Uuid,
    pub goods_code: String,
    pub name: String,
    pub spec_base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    pub base_unit_id: Option<Uuid>,
    pub base_unit_name: String,
    pub category_id: Option<Uuid>,
    pub flags: GoodsFlagsDto,
    pub active: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateSkuRequest {
    pub goods_id: Uuid,
    pub sku_code: String,
    pub unit_id: Option<Uuid>,
    pub unit_name: String,
    pub conversion_rate: String,
    pub package_spec: Option<String>,
    pub barcode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkuDto {
    pub id: Uuid,
    pub goods_id: Uuid,
    pub sku_code: String,
    pub unit_id: Option<Uuid>,
    pub unit_name: String,
    pub conversion_rate: String,
    pub package_spec: Option<String>,
    pub barcode: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnitDto {
    pub id: Uuid,
    pub code: Option<String>,
    pub name: String,
    pub active: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateUnitRequest {
    pub code: Option<String>,
    pub name: String,
}
