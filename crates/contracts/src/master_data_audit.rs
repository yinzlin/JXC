use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasterDataAuditFieldChangeDto {
    pub field: String,
    pub before: Value,
    pub after: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasterDataAuditLogDto {
    pub id: Uuid,
    pub operator_user_id: Option<Uuid>,
    pub operator_name: Option<String>,
    pub operate_type: String,
    pub target_type: String,
    pub target_id: Uuid,
    pub target_code: Option<String>,
    pub target_name: Option<String>,
    pub changes: Vec<MasterDataAuditFieldChangeDto>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MasterDataAuditQuery {
    pub target_type: Option<String>,
    pub target_id: Option<Uuid>,
    pub operator_user_id: Option<Uuid>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}
