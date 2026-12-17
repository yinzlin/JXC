use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CreateImportBatchRequest {
    pub source_system: String,
    pub scope: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ImportBatchListQuery {
    pub status: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImportBatchDto {
    pub id: String,
    pub source_system: String,
    pub scope: String,
    pub status: String,
    pub total_rows: i32,
    pub matched_rows: i32,
    pub conflict_rows: i32,
    pub created_by: Option<String>,
    pub created_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppendImportRowsRequest {
    pub rows: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImportStagingRowDto {
    pub id: String,
    pub row_no: i32,
    pub raw_json: Value,
    pub row_status: String,
    pub target_sku_id: Option<String>,
    pub target_partner_id: Option<String>,
    pub target_warehouse_id: Option<String>,
    pub match_score: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImportCandidateDto {
    pub target_id: String,
    pub name: String,
    pub spec: String,
    pub unit_name: String,
    pub brand: Option<String>,
    pub category_matches: bool,
    pub score: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImportConflictDto {
    pub row: ImportStagingRowDto,
    pub candidates: Vec<ImportCandidateDto>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConfirmImportMatchRequest {
    /// sku | partner | warehouse
    pub entity_type: String,
    pub target_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImportBatchReportDto {
    pub batch: ImportBatchDto,
    pub total_rows: i32,
    pub matched_rows: i32,
    pub conflict_rows: i32,
    pub imported_rows: i32,
    pub sku_coverage: String,
    pub quantity_balanced: bool,
    pub amount_balanced: bool,
    pub document_count_balanced: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RollbackImportBatchRequest {
    pub reason: String,
}
