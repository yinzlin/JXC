//! 跨租户导入器的 JSON schema。
//!
//! 设计原则：
//! - **不含任何 UUID**。所有 FK 用业务键表达（sku / code / order_no / kind+code）。
//! - 导入器按这些业务键在目标 tenant 查找已有实体，存在则复用其 UUID，
//!   不存在则新建并分配新 UUID。
//! - 文件可被 JSON schema 校验工具验证（字段全是基本类型）。

use serde::{Deserialize, Serialize};

/// 顶层导入文件。一份文件 = 一次完整导入。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ImportFile {
    /// 目标 tenant UUID（必须指定；不支持跨 tenant 自动推断）。
    pub target_tenant_id: Option<uuid::Uuid>,

    /// "merge"：已有则跳过，不存在则新建（默认，幂等安全）；
    /// "replace"：先清目标 tenant 的对应表再插入（慎用）。
    #[serde(default = "default_mode")]
    pub mode: String,

    #[serde(default)]
    pub categories: Vec<ImportCategory>,
    #[serde(default)]
    pub warehouses: Vec<ImportWarehouse>,
    #[serde(default)]
    pub partners: Vec<ImportPartner>,
    #[serde(default)]
    pub products: Vec<ImportProduct>,

    /// 采购/销售单据依赖 products + warehouses + partners，
    /// 必须排在基础资料之后导入。
    #[serde(default)]
    pub purchase_orders: Vec<ImportPurchaseOrder>,
    #[serde(default)]
    pub sales_orders: Vec<ImportSalesOrder>,

    /// 库存余额（采购收讫/销售发讫/调整单据生成的结果快照）。
    #[serde(default)]
    pub stock_balances: Vec<ImportStockBalance>,

    /// 库存流水（append-only，导入时做追加不覆盖）。
    #[serde(default)]
    pub stock_movements: Vec<ImportStockMovement>,
}

fn default_mode() -> String {
    "merge".into()
}

// ── 主数据（基础资料） ──────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportCategory {
    pub kind: String, // product | warehouse | partner
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub parent_code: Option<String>,
    #[serde(default)]
    pub sort_order: i32,
    #[serde(default = "default_true")]
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportWarehouse {
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub category_code: Option<String>,
    #[serde(default = "default_true")]
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportPartner {
    /// customer | supplier
    pub kind: String,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub contact_name: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub category_code: Option<String>,
    #[serde(default = "default_true")]
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportProduct {
    /// 业务主键，跨库匹配置信度最高的字段。
    pub sku: String,
    pub name: String,
    #[serde(default)]
    pub specification: Option<String>,
    pub unit: String,
    #[serde(default)]
    pub category_code: Option<String>,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default = "default_true")]
    pub active: bool,
    #[serde(default)]
    pub purchase_allowed: Option<bool>,
    #[serde(default)]
    pub sales_allowed: Option<bool>,
    #[serde(default)]
    pub track_inventory: Option<bool>,
}

// ── 业务单据 ───────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportPurchaseOrder {
    pub order_no: String,
    pub supplier_code: String,
    pub warehouse_code: String,
    /// draft | submitted | partially_received | completed | cancelled
    pub status: String,
    pub lines: Vec<ImportOrderLine>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportSalesOrder {
    pub order_no: String,
    pub customer_code: String,
    pub warehouse_code: String,
    /// draft | submitted | partially_shipped | completed | cancelled
    pub status: String,
    pub lines: Vec<ImportOrderLine>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportOrderLine {
    pub product_sku: String,
    pub quantity: String, // Decimal 用字符串 JSON 安全传输
    #[serde(default)]
    pub received_quantity: Option<String>,
    #[serde(default)]
    pub shipped_quantity: Option<String>,
    pub unit_price: String,
}

// ── 库存 ──────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportStockBalance {
    pub warehouse_code: String,
    pub product_sku: String,
    pub quantity: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportStockMovement {
    pub warehouse_code: String,
    pub product_sku: String,
    /// purchase_receipt | sales_shipment | adjustment_in | adjustment_out
    pub movement_type: String,
    pub quantity: String,
    pub balance_after: String,
    /// 引用类型：purchase_order | sales_order | adjustment
    pub reference_type: String,
    /// 引用的业务单号（order_no 等）
    pub reference_no: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
}

fn default_true() -> bool {
    true
}
