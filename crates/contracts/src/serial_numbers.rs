use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SerialNumberDto {
    pub id: String,
    pub serial_no: String,
    pub sku_id: String,
    pub warehouse_id: String,
    pub cost_layer_id: Option<String>,
    pub status: String,
    pub reference_type: Option<String>,
    pub reference_id: Option<String>,
    pub remark: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterSerialNumbersRequest {
    pub sku_id: String,
    pub warehouse_id: String,
    pub serial_numbers: Vec<String>,
    pub cost_layer_id: Option<String>,
    pub remark: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IssueSerialNumbersRequest {
    pub serial_numbers: Vec<String>,
    pub cost_layer_id: Option<String>,
    pub reference_type: String,
    pub reference_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReturnSerialNumbersRequest {
    pub serial_numbers: Vec<String>,
    pub reference_type: String,
    pub reference_id: String,
}
