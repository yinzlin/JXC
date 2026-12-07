use std::collections::BTreeSet;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use jxc_domain::{
    Page, SkuId, StockBill, StockBillId, StockBillStatus, StockBillType, TenantId, WarehouseId,
};

use crate::AppError;

#[async_trait]
pub trait StockBillRepository: Send + Sync {
    async fn create(&self, bill: &StockBill, idempotency_key: &str) -> Result<StockBill, AppError>;
    async fn find(
        &self,
        tenant_id: TenantId,
        id: StockBillId,
    ) -> Result<Option<StockBill>, AppError>;
    async fn save_status(
        &self,
        bill: &StockBill,
        idempotency_key: &str,
    ) -> Result<StockBill, AppError>;
    async fn execute(
        &self,
        tenant_id: TenantId,
        command: ExecuteStockBill,
    ) -> Result<StockBill, AppError>;
    async fn list(
        &self,
        tenant_id: TenantId,
        readable_warehouse_ids: &BTreeSet<WarehouseId>,
        filter: StockBillFilter,
        pagination: jxc_domain::Pagination,
    ) -> Result<Page<StockBillListItem>, AppError>;
}

#[derive(Debug, Clone, Default)]
pub struct StockBillFilter {
    pub bill_type: Option<StockBillType>,
    pub status: Option<StockBillStatus>,
    pub warehouse_id: Option<WarehouseId>,
    pub sku_id: Option<SkuId>,
    pub legacy_order_id: Option<uuid::Uuid>,
    pub source_doc_no: Option<String>,
    pub date_from: Option<DateTime<Utc>>,
    pub date_to: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct StockBillListItem {
    pub bill: StockBill,
    pub detail_count: i64,
    pub total_amount: jxc_domain::Money4,
    pub total_cost_amount: jxc_domain::Money4,
}

#[derive(Debug, Clone)]
pub struct ExecuteStockBill {
    pub bill_id: StockBillId,
    /// Empty means execute the remaining quantity of every detail.
    pub lines: Vec<ExecuteStockBillLine>,
    pub idempotency_key: String,
}

#[derive(Debug, Clone, Copy)]
pub struct ExecuteStockBillLine {
    pub detail_id: jxc_domain::StockBillDetailId,
    /// Physical count for check bills; execution/receipt quantity otherwise.
    pub quantity: jxc_domain::Qty4,
}
