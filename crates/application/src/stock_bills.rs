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
    /// Reverse all active postings of an executed bill in reverse chronological
    /// order, restore detail execution quantities and return it to approved.
    async fn reverse_execute(
        &self,
        tenant_id: TenantId,
        bill_id: StockBillId,
        actor_id: jxc_domain::UserId,
        idempotency_key: &str,
    ) -> Result<StockBill, AppError>;
    async fn list(
        &self,
        tenant_id: TenantId,
        readable_warehouse_ids: &BTreeSet<WarehouseId>,
        filter: StockBillFilter,
        pagination: jxc_domain::Pagination,
    ) -> Result<Page<StockBillListItem>, AppError>;
    /// Second stage of an in-transit transfer: move stock from the transit
    /// warehouse to the target warehouse and optionally write off the
    /// unreceived difference as a transit shortage.
    async fn receive_transit(
        &self,
        tenant_id: TenantId,
        command: ReceiveTransitBill,
    ) -> Result<StockBill, AppError>;
    /// Default transit warehouse from the `transfer.transit_warehouse_id`
    /// system setting, used when a transfer bill omits its own transit.
    async fn default_transit_warehouse(
        &self,
        tenant_id: TenantId,
    ) -> Result<Option<WarehouseId>, AppError>;

    /// Reload the frozen book quantities of an unexecuted count after stock
    /// movements were allowed by snapshot mode. Implementations must lock the
    /// bill and all affected stock rows in the same transaction.
    async fn recount_check(
        &self,
        tenant_id: TenantId,
        bill_id: StockBillId,
    ) -> Result<(StockBill, Vec<RecountLine>), AppError>;

    /// Tenant count policies, defaulting to strict freezing and average cost.
    async fn count_policy(&self, tenant_id: TenantId) -> Result<CountPolicy, AppError>;
}

#[derive(Debug, Clone, Copy)]
pub struct CountPolicy {
    pub freeze_mode: jxc_domain::CountFreezeMode,
    pub gain_cost_method: jxc_domain::CheckGainCostMethod,
}

#[derive(Debug, Clone)]
pub struct RecountLine {
    pub detail_id: jxc_domain::StockBillDetailId,
    pub line_no: i32,
    pub previous_quantity: jxc_domain::Qty4,
    pub current_quantity: jxc_domain::Qty4,
    pub expire_date: Option<chrono::NaiveDate>,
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
    /// Authorized override for issuing an expired batch; the service records
    /// the reason in the audit trail before calling the repository.
    pub release_expired: bool,
}

#[derive(Debug, Clone)]
pub struct ReceiveTransitBill {
    pub bill_id: StockBillId,
    /// Empty means receive the full remaining in-transit quantity.
    pub lines: Vec<ExecuteStockBillLine>,
    /// Write off whatever stays in transit after this receipt as shortage.
    pub shortage: bool,
    pub idempotency_key: String,
    pub release_expired: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ExecuteStockBillLine {
    pub detail_id: jxc_domain::StockBillDetailId,
    /// Physical count for check bills; execution/receipt quantity otherwise.
    pub quantity: jxc_domain::Qty4,
    /// Cost layer selected for a specific-costing issue.
    pub cost_layer_id: Option<jxc_domain::CostLayerId>,
}
