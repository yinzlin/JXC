use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttributeDefinitionDto {
    pub id: String,
    pub code: String,
    pub name: String,
    pub value_type: String,
    pub version: String,
    pub status: String,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub max_length: Option<i32>,
    pub options: Vec<String>,
    pub industry_code: Option<String>,
    pub remark: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateAttributeDefinitionRequest {
    pub code: String,
    pub name: String,
    pub value_type: String,
    pub version: String,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub max_length: Option<i32>,
    pub options: Vec<String>,
    pub industry_code: Option<String>,
    pub remark: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateAttributeDefinitionRequest {
    pub name: String,
    pub version: String,
    pub status: String,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub max_length: Option<i32>,
    pub options: Vec<String>,
    pub industry_code: Option<String>,
    pub remark: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoodsAttributeValueDto {
    pub id: String,
    pub goods_id: String,
    pub definition_id: String,
    pub definition_code: String,
    pub definition_name: String,
    pub value_type: String,
    pub value: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetGoodsAttributeValueRequest {
    pub goods_id: String,
    pub definition_id: String,
    pub value: String,
}
