use chrono::{DateTime, NaiveDate, Utc};
pub use jxc_domain::{PartnerAttributes, ProductAttributes, WarehouseAttributes};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateProductRequest {
    pub sku: String,
    pub name: String,
    pub specification: Option<String>,
    pub unit: String,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    #[serde(default)]
    pub attributes: ProductAttributes,
    #[serde(default)]
    pub image_url: Option<String>,
    /// 新版旧商品页默认开启：同事务创建共享物料与默认 SKU 并绑定。
    /// 旧 API 客户端省略时保持仅创建旧商品资料。
    #[serde(default)]
    pub create_shared_goods: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateProductRequest {
    pub name: String,
    pub specification: Option<String>,
    pub unit: String,
    pub active: bool,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    #[serde(default)]
    pub attributes: Option<ProductAttributes>,
    #[serde(default)]
    pub image_url: Option<String>,
    /// 新版旧商品页在读取并展示绑定物料后显式开启；旧 API 客户端默认不反向覆盖 goods。
    #[serde(default)]
    pub sync_to_goods: bool,
    /// 新版页面相对物料快照实际修改的共享字段；缺省时由服务端按旧商品前后差异推断。
    #[serde(default)]
    pub sync_goods_fields: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductDto {
    pub id: Uuid,
    pub sku: String,
    pub name: String,
    pub display_name: String,
    pub display_alias_id: Option<Uuid>,
    pub display_alias_sort_order: Option<i32>,
    pub specification: Option<String>,
    pub image_url: Option<String>,
    pub unit: String,
    pub base_unit_id: Uuid,
    pub category_id: Option<Uuid>,
    pub attributes: ProductAttributes,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateWarehouseRequest {
    pub code: String,
    pub name: String,
    pub address: Option<String>,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    #[serde(default)]
    pub attributes: WarehouseAttributes,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateWarehouseRequest {
    pub name: String,
    pub address: Option<String>,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    #[serde(default)]
    pub attributes: Option<WarehouseAttributes>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WarehouseDto {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub display_name: String,
    pub display_alias_id: Option<Uuid>,
    pub display_alias_sort_order: Option<i32>,
    pub address: Option<String>,
    pub category_id: Option<Uuid>,
    pub attributes: WarehouseAttributes,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreatePartnerRequest {
    pub kind: String,
    #[serde(default)]
    pub roles: Option<Vec<String>>,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    pub code: String,
    pub name: String,
    pub contact_name: Option<String>,
    pub phone: Option<String>,
    #[serde(default)]
    pub attributes: PartnerAttributes,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdatePartnerRequest {
    pub name: String,
    pub contact_name: Option<String>,
    pub phone: Option<String>,
    pub active: bool,
    #[serde(default)]
    pub roles: Option<Vec<String>>,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    #[serde(default)]
    pub attributes: Option<PartnerAttributes>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CategoryDto {
    pub id: Uuid,
    pub kind: String,
    pub parent_id: Option<Uuid>,
    pub code: String,
    pub name: String,
    pub sort_order: i32,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateCategoryRequest {
    pub kind: String,
    #[serde(default)]
    pub parent_id: Option<Uuid>,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub sort_order: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCategoryRequest {
    #[serde(default)]
    pub parent_id: Option<Uuid>,
    pub name: String,
    #[serde(default)]
    pub sort_order: i32,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReorderCategoryRequest {
    pub category_id: Uuid,
    pub sibling_id: Uuid,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductUnitDto {
    pub id: Uuid,
    pub product_id: Uuid,
    pub name: String,
    pub factor_to_base: rust_decimal::Decimal,
    pub is_base: bool,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateProductUnitRequest {
    pub name: String,
    pub factor_to_base: rust_decimal::Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateProductUnitRequest {
    pub name: String,
    pub factor_to_base: rust_decimal::Decimal,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AliasDto {
    pub id: Uuid,
    pub owner_kind: String,
    pub owner_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goods_id: Option<Uuid>,
    #[serde(default = "default_alias_type")]
    pub alias_type: String,
    pub name: String,
    pub sort_order: i32,
    pub source: String,
    pub active: bool,
    pub historical_changed_at: Option<DateTime<Utc>>,
    pub changed_by: Option<Uuid>,
    pub reason: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateAliasRequest {
    pub name: String,
    #[serde(default)]
    pub alias_type: Option<String>,
}

fn default_alias_type() -> String {
    "name".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateAliasRequest {
    pub name: String,
    pub active: bool,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayAliasRequest {
    pub sort_order: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductBarcodeDto {
    pub id: Uuid,
    pub product_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sku_id: Option<Uuid>,
    pub code_type: String,
    pub code_value: String,
    pub is_primary: bool,
    pub active: bool,
    pub valid_from: Option<NaiveDate>,
    pub valid_to: Option<NaiveDate>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateProductBarcodeRequest {
    pub code_type: String,
    pub code_value: String,
    /// 新模型页面可显式指定 SKU；旧页面省略时仍按旧商品默认绑定回填。
    #[serde(default)]
    pub sku_id: Option<Uuid>,
    #[serde(default)]
    pub is_primary: bool,
    #[serde(default)]
    pub valid_from: Option<NaiveDate>,
    #[serde(default)]
    pub valid_to: Option<NaiveDate>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateProductBarcodeRequest {
    pub code_type: String,
    pub code_value: String,
    pub active: bool,
    #[serde(default)]
    pub is_primary: bool,
    #[serde(default)]
    pub valid_from: Option<NaiveDate>,
    #[serde(default)]
    pub valid_to: Option<NaiveDate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductBarcodeExportRow {
    pub product_sku: String,
    pub code_type: String,
    pub code_value: String,
    pub is_primary: bool,
    pub active: bool,
    pub valid_from: Option<NaiveDate>,
    pub valid_to: Option<NaiveDate>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProductBarcodeImportRow {
    pub product_sku: String,
    pub code_type: String,
    pub code_value: String,
    #[serde(default)]
    pub is_primary: bool,
    #[serde(default = "default_true")]
    pub active: bool,
    #[serde(default)]
    pub valid_from: Option<NaiveDate>,
    #[serde(default)]
    pub valid_to: Option<NaiveDate>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProductBarcodeImportRequest {
    pub rows: Vec<ProductBarcodeImportRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductBarcodeImportConflict {
    pub row: usize,
    pub product_sku: String,
    pub code_value: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProductBarcodeImportReport {
    pub created: usize,
    pub updated: usize,
    pub conflicts: Vec<ProductBarcodeImportConflict>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScaleDeviceDto {
    pub id: Uuid,
    pub warehouse_id: Option<Uuid>,
    pub warehouse_name: Option<String>,
    pub code: String,
    pub name: String,
    pub barcode_prefix: String,
    pub plu_length: u8,
    pub value_kind: String,
    pub value_digits: u8,
    pub value_decimal_places: u8,
    pub check_digit: bool,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateScaleDeviceRequest {
    #[serde(default)]
    pub warehouse_id: Option<Uuid>,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub barcode_prefix: String,
    pub plu_length: u8,
    pub value_kind: String,
    pub value_digits: u8,
    pub value_decimal_places: u8,
    #[serde(default)]
    pub check_digit: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateScaleDeviceRequest {
    #[serde(default)]
    pub warehouse_id: Option<Uuid>,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub barcode_prefix: String,
    pub plu_length: u8,
    pub value_kind: String,
    pub value_digits: u8,
    pub value_decimal_places: u8,
    #[serde(default)]
    pub check_digit: bool,
    #[serde(default = "default_true")]
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductScaleCodeDto {
    pub id: Uuid,
    pub product_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sku_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sku_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goods_name: Option<String>,
    pub scale_device_id: Uuid,
    pub device_code: String,
    pub device_name: String,
    pub plu: String,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateProductScaleCodeRequest {
    pub scale_device_id: Uuid,
    pub plu: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateProductScaleCodeRequest {
    pub plu: String,
    #[serde(default = "default_true")]
    pub active: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScaleBarcodeParseRequest {
    #[serde(default)]
    pub device_id: Option<Uuid>,
    #[serde(default)]
    pub device_code: Option<String>,
    pub barcode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScaleBarcodeParseResultDto {
    pub device_id: Uuid,
    pub device_code: String,
    pub device_name: String,
    pub plu: String,
    pub value_kind: String,
    pub value: Decimal,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sku_id: Option<Uuid>,
    pub product: ProductDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductPartnerLinkDto {
    pub id: Uuid,
    pub product_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goods_id: Option<Uuid>,
    pub partner_id: Option<Uuid>,
    pub partner_role: String,
    pub product_name: Option<String>,
    pub product_code: Option<String>,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateProductPartnerLinkRequest {
    pub product_id: Uuid,
    #[serde(default)]
    pub partner_id: Option<Uuid>,
    pub partner_role: String,
    #[serde(default)]
    pub product_name: Option<String>,
    #[serde(default)]
    pub product_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateProductPartnerLinkRequest {
    pub product_id: Uuid,
    #[serde(default)]
    pub partner_id: Option<Uuid>,
    pub partner_role: String,
    #[serde(default)]
    pub product_name: Option<String>,
    #[serde(default)]
    pub product_code: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PartnerDto {
    pub id: Uuid,
    pub kind: String,
    pub roles: Vec<String>,
    pub category_id: Option<Uuid>,
    pub attributes: PartnerAttributes,
    pub code: String,
    pub name: String,
    pub display_name: String,
    pub display_alias_id: Option<Uuid>,
    pub display_alias_sort_order: Option<i32>,
    pub contact_name: Option<String>,
    pub phone: Option<String>,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
