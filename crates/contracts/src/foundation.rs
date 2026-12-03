use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use jxc_domain::{DictionaryType, EmployeeRole};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CompanyDto {
    pub tenant_id: Uuid,
    pub name: String,
    pub short_name: Option<String>,
    pub unified_social_credit_code: Option<String>,
    pub contact_name: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub address: Option<String>,
    pub invoice_title: Option<String>,
    pub tax_number: Option<String>,
    pub invoice_address: Option<String>,
    pub invoice_phone: Option<String>,
    pub invoice_email: Option<String>,
    pub bank_name: Option<String>,
    pub bank_account_name: Option<String>,
    pub bank_account_no: Option<String>,
    pub remark: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SaveCompanyRequest {
    pub name: String,
    pub short_name: Option<String>,
    pub unified_social_credit_code: Option<String>,
    pub contact_name: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub address: Option<String>,
    pub invoice_title: Option<String>,
    pub tax_number: Option<String>,
    pub invoice_address: Option<String>,
    pub invoice_phone: Option<String>,
    pub invoice_email: Option<String>,
    pub bank_name: Option<String>,
    pub bank_account_name: Option<String>,
    pub bank_account_no: Option<String>,
    pub remark: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DepartmentDto {
    pub id: Uuid,
    pub parent_id: Option<Uuid>,
    pub code: String,
    pub name: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SaveDepartmentRequest {
    pub code: String,
    pub name: String,
    pub parent_id: Option<Uuid>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EmployeeDto {
    pub id: Uuid,
    pub department_id: Option<Uuid>,
    pub code: String,
    pub name: String,
    pub roles: Vec<EmployeeRole>,
    pub phone: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SaveEmployeeRequest {
    pub code: String,
    pub name: String,
    pub department_id: Option<Uuid>,
    pub roles: Vec<EmployeeRole>,
    pub phone: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UnitGroupDto {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub active: bool,
    pub units: Vec<UnitGroupUnitDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UnitGroupUnitDto {
    pub id: Option<Uuid>,
    pub name: String,
    pub factor_to_base: Decimal,
    pub is_base: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SaveUnitGroupRequest {
    pub code: String,
    pub name: String,
    pub active: bool,
    pub units: Vec<UnitGroupUnitDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DictionaryEntryDto {
    pub id: Uuid,
    pub dictionary_type: DictionaryType,
    pub code: String,
    pub name: String,
    pub sort_order: i32,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SaveDictionaryEntryRequest {
    pub dictionary_type: DictionaryType,
    pub code: String,
    pub name: String,
    pub sort_order: i32,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SystemSettingDto {
    pub setting_key: String,
    pub value: Value,
    pub description: Option<String>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SaveSystemSettingRequest {
    pub setting_key: String,
    pub value: Value,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FoundationOptionsDto {
    pub costing_methods: Vec<String>,
    pub dictionary_types: Vec<String>,
    pub employee_roles: Vec<String>,
    pub industry_extensions: Vec<IndustryExtensionOptionDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IndustryExtensionOptionDto {
    pub code: String,
    pub name: String,
    pub enabled_by_default: bool,
}
