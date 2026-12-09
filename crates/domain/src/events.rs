use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{
    AlertId, ProductId, PurchaseOrderId, SalesOrderId, SkuId, StockId, TenantId, WarehouseId,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DomainEvent {
    PurchaseOrderCreated {
        tenant_id: TenantId,
        order_id: PurchaseOrderId,
        occurred_at: DateTime<Utc>,
    },
    PurchaseReceived {
        tenant_id: TenantId,
        order_id: PurchaseOrderId,
        warehouse_id: WarehouseId,
        lines: Vec<EventLine>,
        occurred_at: DateTime<Utc>,
    },
    SalesOrderCreated {
        tenant_id: TenantId,
        order_id: SalesOrderId,
        occurred_at: DateTime<Utc>,
    },
    SalesShipped {
        tenant_id: TenantId,
        order_id: SalesOrderId,
        warehouse_id: WarehouseId,
        lines: Vec<EventLine>,
        occurred_at: DateTime<Utc>,
    },
    StockAdjusted {
        tenant_id: TenantId,
        warehouse_id: WarehouseId,
        product_id: ProductId,
        quantity: String,
        occurred_at: DateTime<Utc>,
    },
    ExpiryAlertRaised {
        tenant_id: TenantId,
        alert_id: AlertId,
        stock_id: StockId,
        warehouse_id: WarehouseId,
        sku_id: SkuId,
        batch_no: String,
        expire_date: chrono::NaiveDate,
        alert_type: String,
        generation: i64,
        quantity: String,
        occurred_at: DateTime<Utc>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EventLine {
    pub product_id: ProductId,
    #[serde(default)]
    pub line_id: Option<String>,
    pub quantity: String,
}

impl DomainEvent {
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::PurchaseOrderCreated { .. } => "purchase_order.created",
            Self::PurchaseReceived { .. } => "purchase.received",
            Self::SalesOrderCreated { .. } => "sales_order.created",
            Self::SalesShipped { .. } => "sales.shipped",
            Self::StockAdjusted { .. } => "stock.adjusted",
            Self::ExpiryAlertRaised { .. } => "stock.expiry_alert.raised",
        }
    }

    pub fn tenant_id(&self) -> TenantId {
        match self {
            Self::PurchaseOrderCreated { tenant_id, .. }
            | Self::PurchaseReceived { tenant_id, .. }
            | Self::SalesOrderCreated { tenant_id, .. }
            | Self::SalesShipped { tenant_id, .. }
            | Self::StockAdjusted { tenant_id, .. }
            | Self::ExpiryAlertRaised { tenant_id, .. } => *tenant_id,
        }
    }
}
