use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExpiryAlertDto {
    pub id: Uuid,
    pub stock_id: Uuid,
    pub warehouse_id: Uuid,
    pub sku_id: Uuid,
    pub sku_code: String,
    pub sku_name: String,
    pub batch_no: String,
    pub expire_date: NaiveDate,
    pub alert_type: String,
    pub status: String,
    pub generation: i64,
    pub quantity: String,
    pub available_quantity: String,
    pub days_remaining: i64,
    pub unread: bool,
    pub first_alert_at: DateTime<Utc>,
    pub last_alert_at: DateTime<Utc>,
    pub handled_at: Option<DateTime<Utc>>,
    pub handled_by: Option<Uuid>,
    pub handled_by_name: Option<String>,
    pub handle_remark: Option<String>,
    pub resolved_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpiryAlertSummaryDto {
    pub unread: i64,
    pub expired_unread: i64,
    pub expiring_unread: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HandleExpiryAlertRequest {
    pub remark: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpiryWebhookConfigDto {
    pub enabled: bool,
    pub endpoint_url: String,
    pub has_signing_secret: bool,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SaveExpiryWebhookConfigRequest {
    pub enabled: bool,
    pub endpoint_url: String,
    /// `None` or an empty string retains the current secret. It is never returned by GET.
    pub signing_secret: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpiryScanResultDto {
    pub events: u64,
}
