use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalMappingDto {
    pub id: Uuid,
    pub entity_type: String,
    pub source_system: String,
    pub source_code: String,
    pub target_id: Uuid,
    pub match_type: String,
    /// 四位小数；1.0000 表示完全确信。
    pub confidence: String,
    pub batch_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindExternalMappingRequest {
    pub entity_type: String,
    pub source_system: String,
    pub source_code: String,
    pub target_id: Uuid,
    /// 手工绑定可省略，服务端固定为 manual/1.0000。
    pub match_type: Option<String>,
    pub confidence: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnbindExternalMappingResponse {
    pub id: Uuid,
    pub unbound: bool,
}
