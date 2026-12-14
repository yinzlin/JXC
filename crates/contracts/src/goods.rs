use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateGoodsWithDefaultSkuRequest {
    #[serde(flatten)]
    pub goods: CreateGoodsRequest,
    /// 为空时使用物料基准单位，换算率固定为 1。
    #[serde(default)]
    pub sku_code: Option<String>,
    #[serde(default)]
    pub barcode: Option<String>,
    #[serde(default)]
    pub package_spec: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateGoodsRequest {
    pub name: String,
    #[serde(default)]
    pub spec_base: Option<String>,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub base_unit_id: Option<Uuid>,
    pub base_unit_name: String,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    /// None 表示本次不修改；Some(None) 表示清空参考价。
    #[serde(default)]
    pub reference_purchase_price: Option<Option<rust_decimal::Decimal>>,
    #[serde(default)]
    pub reference_sale_price: Option<Option<rust_decimal::Decimal>>,
    #[serde(default)]
    pub flags: GoodsFlagsDto,
    pub active: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateSkuRequest {
    #[serde(default)]
    pub unit_id: Option<Uuid>,
    pub unit_name: String,
    pub conversion_rate: String,
    #[serde(default)]
    pub package_spec: Option<String>,
    #[serde(default)]
    pub barcode: Option<String>,
    pub active: bool,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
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
pub struct GoodsWithDefaultSkuDto {
    pub goods: GoodsDto,
    pub sku: SkuDto,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    pub reference_purchase_price: Option<rust_decimal::Decimal>,
    pub reference_sale_price: Option<rust_decimal::Decimal>,
    pub flags: GoodsFlagsDto,
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_to_goods_id: Option<Uuid>,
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

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DeactivationImpactDto {
    pub blocked: bool,
    pub open_stock_bills: Vec<String>,
    pub open_legacy_orders: Vec<String>,
    pub bound_product_ids: Vec<Uuid>,
    pub open_stock_bill_count: i64,
    pub open_legacy_order_count: i64,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GoodsMergeRequest {
    pub target_goods_id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoodsMergeImpactDto {
    pub source_goods_id: Uuid,
    pub target_goods_id: Uuid,
    pub allowed: bool,
    pub source_active: bool,
    pub target_active: bool,
    pub base_unit_compatible: bool,
    pub source_sku_count: i64,
    pub active_sku_count: i64,
    pub stock_row_count: i64,
    pub stock_warehouse_count: i64,
    pub external_mapping_count: i64,
    pub external_mapping_conflict_count: i64,
    pub external_mapping_conflicts: Vec<String>,
    pub open_stock_bills: Vec<String>,
    pub open_legacy_orders: Vec<String>,
    pub open_stock_bill_count: i64,
    pub open_legacy_order_count: i64,
    pub blockers: Vec<String>,
    pub history_warning: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoodsMergeResultDto {
    pub source: GoodsDto,
    pub target: GoodsDto,
    pub moved_sku_count: i64,
    pub moved_external_mapping_count: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SkuScanRequest {
    pub code: String,
    /// 指定电子秤设备时，先按设备规则解析称码，再定位 PLU 绑定的 SKU。
    #[serde(default)]
    pub device_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkuScanCandidateDto {
    pub sku: SkuDto,
    pub goods: GoodsDto,
    pub matched_by: Vec<String>,
    pub product_id: Option<Uuid>,
    pub product_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkuScanResultDto {
    /// resolved = 唯一 SKU；ambiguous = 多 SKU；unbound = 仅找到未绑定旧商品；not_found = 无匹配。
    pub status: String,
    pub code: String,
    pub candidates: Vec<SkuScanCandidateDto>,
    pub unbound_product_id: Option<Uuid>,
    pub unbound_product_code: Option<String>,
    pub scale_plu: Option<String>,
    pub scale_value_kind: Option<String>,
    pub scale_value: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkuLegacyProductDto {
    pub sku_id: Uuid,
    pub product_id: Option<Uuid>,
    pub product_code: Option<String>,
    pub product_name: Option<String>,
    pub bound: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
