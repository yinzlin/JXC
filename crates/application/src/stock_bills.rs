use async_trait::async_trait;

use jxc_domain::{StockBill, StockBillId, TenantId};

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
