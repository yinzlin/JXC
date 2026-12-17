use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    CostingMethod, DepartmentId, DictionaryEntryId, DomainError, EmployeeId,
    FOOD_EXTENSION_SETTING_KEY, TenantId, UnitGroupId, UserId,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompanyProfileChanges {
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompanyProfile {
    pub tenant_id: TenantId,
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
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl CompanyProfile {
    pub fn new(tenant_id: TenantId, name: String) -> Result<Self, DomainError> {
        let now = Utc::now();
        let company = Self {
            tenant_id,
            name,
            short_name: None,
            unified_social_credit_code: None,
            contact_name: None,
            phone: None,
            email: None,
            address: None,
            invoice_title: None,
            tax_number: None,
            invoice_address: None,
            invoice_phone: None,
            invoice_email: None,
            bank_name: None,
            bank_account_name: None,
            bank_account_no: None,
            remark: None,
            created_at: now,
            updated_at: now,
        };
        company.validate()?;
        Ok(company)
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        validate_length(&self.name, "公司名称", 200)?;
        validate_optional_length(&self.short_name, "公司简称", 100)?;
        validate_optional_length(&self.unified_social_credit_code, "统一社会信用代码", 32)?;
        validate_optional_length(&self.contact_name, "联系人", 100)?;
        validate_optional_length(&self.phone, "联系电话", 50)?;
        validate_optional_length(&self.email, "电子邮箱", 254)?;
        validate_optional_length(&self.address, "公司地址", 500)?;
        validate_optional_length(&self.invoice_title, "开票名称", 200)?;
        validate_optional_length(&self.tax_number, "纳税人识别号", 32)?;
        validate_optional_length(&self.invoice_address, "开票地址", 500)?;
        validate_optional_length(&self.invoice_phone, "开票电话", 50)?;
        validate_optional_length(&self.invoice_email, "开票邮箱", 254)?;
        validate_optional_length(&self.bank_name, "开户银行", 200)?;
        validate_optional_length(&self.bank_account_name, "银行账户名称", 200)?;
        validate_optional_length(&self.bank_account_no, "银行账号", 64)?;
        validate_optional_length(&self.remark, "备注", 1000)?;
        Ok(())
    }

    pub fn update(&mut self, changes: CompanyProfileChanges) -> Result<(), DomainError> {
        self.name = changes.name.trim().to_string();
        self.short_name = normalize_optional(changes.short_name);
        self.unified_social_credit_code = normalize_optional(changes.unified_social_credit_code);
        self.contact_name = normalize_optional(changes.contact_name);
        self.phone = normalize_optional(changes.phone);
        self.email = normalize_optional(changes.email);
        self.address = normalize_optional(changes.address);
        self.invoice_title = normalize_optional(changes.invoice_title);
        self.tax_number = normalize_optional(changes.tax_number);
        self.invoice_address = normalize_optional(changes.invoice_address);
        self.invoice_phone = normalize_optional(changes.invoice_phone);
        self.invoice_email = normalize_optional(changes.invoice_email);
        self.bank_name = normalize_optional(changes.bank_name);
        self.bank_account_name = normalize_optional(changes.bank_account_name);
        self.bank_account_no = normalize_optional(changes.bank_account_no);
        self.remark = normalize_optional(changes.remark);
        self.updated_at = Utc::now();
        self.validate()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Department {
    pub id: DepartmentId,
    pub tenant_id: TenantId,
    pub parent_id: Option<DepartmentId>,
    pub code: String,
    pub name: String,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Department {
    pub fn new(
        tenant_id: TenantId,
        parent_id: Option<DepartmentId>,
        code: String,
        name: String,
    ) -> Result<Self, DomainError> {
        let now = Utc::now();
        let department = Self {
            id: DepartmentId::new(),
            tenant_id,
            parent_id,
            code,
            name,
            active: true,
            created_at: now,
            updated_at: now,
        };
        department.validate()?;
        Ok(department)
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        if self.parent_id == Some(self.id) {
            return Err(DomainError::validation("上级部门不能是部门自身"));
        }
        validate_code(&self.code, "部门编码")?;
        validate_length(&self.name, "部门名称", 200)?;
        Ok(())
    }

    pub fn update(
        &mut self,
        parent_id: Option<DepartmentId>,
        name: String,
        active: bool,
    ) -> Result<(), DomainError> {
        self.parent_id = parent_id;
        self.name = name;
        self.active = active;
        self.updated_at = Utc::now();
        self.validate()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum EmployeeRole {
    Purchase,
    Sales,
    Warehouse,
    Finance,
}

impl EmployeeRole {
    pub const ALL: [Self; 4] = [Self::Purchase, Self::Sales, Self::Warehouse, Self::Finance];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Purchase => "purchase",
            Self::Sales => "sales",
            Self::Warehouse => "warehouse",
            Self::Finance => "finance",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "purchase" => Ok(Self::Purchase),
            "sales" => Ok(Self::Sales),
            "warehouse" => Ok(Self::Warehouse),
            "finance" => Ok(Self::Finance),
            _ => Err(DomainError::validation("人员角色无效")),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Employee {
    pub id: EmployeeId,
    pub tenant_id: TenantId,
    pub department_id: Option<DepartmentId>,
    pub code: String,
    pub name: String,
    pub roles: Vec<EmployeeRole>,
    pub phone: Option<String>,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Employee {
    pub fn new(
        tenant_id: TenantId,
        department_id: Option<DepartmentId>,
        code: String,
        name: String,
        roles: Vec<EmployeeRole>,
        phone: Option<String>,
    ) -> Result<Self, DomainError> {
        let now = Utc::now();
        let mut employee = Self {
            id: EmployeeId::new(),
            tenant_id,
            department_id,
            code,
            name,
            roles,
            phone,
            active: true,
            created_at: now,
            updated_at: now,
        };
        employee.normalize()?;
        Ok(employee)
    }

    pub fn normalize(&mut self) -> Result<(), DomainError> {
        self.code = self.code.trim().to_string();
        self.name = self.name.trim().to_string();
        self.phone = normalize_optional(self.phone.take());
        self.roles.sort_unstable();
        self.roles.dedup();
        self.validate()
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        validate_code(&self.code, "人员编码")?;
        validate_length(&self.name, "姓名", 100)?;
        if self.roles.is_empty() {
            return Err(DomainError::validation("人员至少需要一个业务角色"));
        }
        if self
            .phone
            .as_ref()
            .is_some_and(|value| value.chars().count() > 50)
        {
            return Err(DomainError::validation("手机号长度不能超过 50 个字符"));
        }
        Ok(())
    }

    pub fn update(
        &mut self,
        department_id: Option<DepartmentId>,
        name: String,
        roles: Vec<EmployeeRole>,
        phone: Option<String>,
        active: bool,
    ) -> Result<(), DomainError> {
        self.department_id = department_id;
        self.name = name;
        self.roles = roles;
        self.phone = phone;
        self.active = active;
        self.updated_at = Utc::now();
        self.normalize()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UnitGroup {
    pub id: UnitGroupId,
    pub tenant_id: TenantId,
    pub code: String,
    pub name: String,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl UnitGroup {
    pub fn new(tenant_id: TenantId, code: String, name: String) -> Result<Self, DomainError> {
        let now = Utc::now();
        let group = Self {
            id: UnitGroupId::new(),
            tenant_id,
            code,
            name,
            active: true,
            created_at: now,
            updated_at: now,
        };
        group.validate()?;
        Ok(group)
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        validate_code(&self.code, "单位组编码")?;
        validate_length(&self.name, "单位组名称", 100)?;
        Ok(())
    }

    pub fn update(&mut self, name: String, active: bool) -> Result<(), DomainError> {
        self.name = name;
        self.active = active;
        self.updated_at = Utc::now();
        self.validate()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UnitGroupUnit {
    pub id: Uuid,
    pub unit_group_id: UnitGroupId,
    pub name: String,
    pub factor_to_base: Decimal,
    pub is_base: bool,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl UnitGroupUnit {
    pub fn validate(&self) -> Result<(), DomainError> {
        validate_length(&self.name, "单位名称", 50)?;
        if self.factor_to_base <= Decimal::ZERO {
            return Err(DomainError::validation("单位换算率必须大于 0"));
        }
        if self.is_base && self.factor_to_base != Decimal::ONE {
            return Err(DomainError::validation("基准单位换算率必须为 1"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DictionaryType {
    Region,
    SettlementMethod,
    MovementType,
    Currency,
    PriceLevel,
}

impl DictionaryType {
    pub const ALL: [Self; 5] = [
        Self::Region,
        Self::SettlementMethod,
        Self::MovementType,
        Self::Currency,
        Self::PriceLevel,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Region => "region",
            Self::SettlementMethod => "settlement_method",
            Self::MovementType => "movement_type",
            Self::Currency => "currency",
            Self::PriceLevel => "price_level",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == value)
            .ok_or_else(|| DomainError::validation("字典类型无效"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DictionaryEntry {
    pub id: DictionaryEntryId,
    pub tenant_id: TenantId,
    pub dictionary_type: DictionaryType,
    pub code: String,
    pub name: String,
    pub sort_order: i32,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl DictionaryEntry {
    pub fn new(
        tenant_id: TenantId,
        dictionary_type: DictionaryType,
        code: String,
        name: String,
        sort_order: i32,
    ) -> Result<Self, DomainError> {
        let now = Utc::now();
        let entry = Self {
            id: DictionaryEntryId::new(),
            tenant_id,
            dictionary_type,
            code,
            name,
            sort_order,
            active: true,
            created_at: now,
            updated_at: now,
        };
        entry.validate()?;
        Ok(entry)
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        validate_code(&self.code, "字典编码")?;
        validate_length(&self.name, "字典名称", 100)?;
        if !(0..=9999).contains(&self.sort_order) {
            return Err(DomainError::validation("字典排序必须在 0 到 9999 之间"));
        }
        Ok(())
    }

    pub fn update(
        &mut self,
        name: String,
        sort_order: i32,
        active: bool,
    ) -> Result<(), DomainError> {
        self.name = name;
        self.sort_order = sort_order;
        self.active = active;
        self.updated_at = Utc::now();
        self.validate()
    }
}

pub const CHECK_FREEZE_MODE_SETTING_KEY: &str = "inventory.check.freeze_mode";
pub const CHECK_GAIN_COST_METHOD_SETTING_KEY: &str = "inventory.check.gain_cost_method";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CountFreezeMode {
    /// Submitted/approved counts block all other postings on snapshot rows.
    #[default]
    Strict,
    /// Other postings are allowed, but count execution rejects drift between
    /// its frozen snapshot and the current book quantity.
    Snapshot,
}

impl CountFreezeMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "strict" => Some(Self::Strict),
            "snapshot" => Some(Self::Snapshot),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::Snapshot => "snapshot",
        }
    }

    pub fn blocks_other_postings(self) -> bool {
        self == Self::Strict
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CheckGainCostMethod {
    /// Current moving-average cost of the counted stock row.
    #[default]
    Average,
    /// Most recent receipt cost for the same SKU/warehouse/batch.
    LastReceipt,
    /// Explicit unit price on the count detail line.
    Specified,
}

impl CheckGainCostMethod {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "average" => Some(Self::Average),
            "last_receipt" => Some(Self::LastReceipt),
            "specified" => Some(Self::Specified),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Average => "average",
            Self::LastReceipt => "last_receipt",
            Self::Specified => "specified",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SystemSetting {
    pub id: Uuid,
    pub tenant_id: TenantId,
    pub setting_key: String,
    pub value: Value,
    pub description: Option<String>,
    pub updated_by: Option<UserId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl SystemSetting {
    pub fn validate(&self) -> Result<(), DomainError> {
        if self.setting_key.trim().is_empty() || self.setting_key.len() > 100 {
            return Err(DomainError::validation("配置键长度必须为 1 到 100 个字符"));
        }
        if serde_json::to_vec(&self.value)
            .map_err(|error| DomainError::validation(error.to_string()))?
            .len()
            > 16 * 1024
        {
            return Err(DomainError::validation("配置值不能超过 16 KiB"));
        }
        if self
            .description
            .as_ref()
            .is_some_and(|value| value.chars().count() > 500)
        {
            return Err(DomainError::validation("配置说明不能超过 500 个字符"));
        }
        if self.setting_key == CostingMethod::SETTING_KEY
            && self
                .value
                .as_str()
                .and_then(CostingMethod::parse_setting)
                .is_none()
        {
            return Err(DomainError::validation(
                "成本核算方式必须是 moving_average、monthly_average、fifo 或 specific",
            ));
        }
        if self.setting_key == CHECK_FREEZE_MODE_SETTING_KEY
            && self
                .value
                .as_str()
                .and_then(CountFreezeMode::parse)
                .is_none()
        {
            return Err(DomainError::validation(
                "盘点冻结策略必须是 strict（冻结）或 snapshot（快照重算）",
            ));
        }
        if self.setting_key == CHECK_GAIN_COST_METHOD_SETTING_KEY
            && self
                .value
                .as_str()
                .and_then(CheckGainCostMethod::parse)
                .is_none()
        {
            return Err(DomainError::validation(
                "盘盈成本策略必须是 average、last_receipt 或 specified",
            ));
        }
        if self.setting_key == "stock.expiry.warning_days" {
            let days = self.value.as_i64().or_else(|| {
                self.value
                    .as_str()
                    .and_then(|value| value.parse::<i64>().ok())
            });
            if !days.is_some_and(|days| (1..=3650).contains(&days)) {
                return Err(DomainError::validation(
                    "效期预警天数必须是 1 到 3650 的整数",
                ));
            }
        }
        if self.setting_key == FOOD_EXTENSION_SETTING_KEY && !self.value.is_boolean() {
            return Err(DomainError::validation("行业扩展开关必须是布尔值"));
        }
        Ok(())
    }
}

/// 创建租户时写入的通用字典；地区分类因业务差异不预置。
pub fn default_dictionary_entries(tenant_id: TenantId) -> Vec<DictionaryEntry> {
    let entries = [
        (DictionaryType::SettlementMethod, "cash", "现金", 0),
        (
            DictionaryType::SettlementMethod,
            "bank_transfer",
            "银行转账",
            10,
        ),
        (DictionaryType::SettlementMethod, "wechat", "微信", 20),
        (DictionaryType::SettlementMethod, "alipay", "支付宝", 30),
        (DictionaryType::SettlementMethod, "monthly", "月结", 40),
        (
            DictionaryType::MovementType,
            "purchase_receipt",
            "采购入库",
            0,
        ),
        (
            DictionaryType::MovementType,
            "purchase_return",
            "采购退货",
            10,
        ),
        (
            DictionaryType::MovementType,
            "sales_shipment",
            "销售出库",
            20,
        ),
        (DictionaryType::MovementType, "sales_return", "销售退货", 30),
        (DictionaryType::MovementType, "transfer_in", "调拨入库", 40),
        (DictionaryType::MovementType, "transfer_out", "调拨出库", 50),
        (DictionaryType::MovementType, "other_in", "其他入库", 60),
        (DictionaryType::MovementType, "other_out", "其他出库", 70),
        (
            DictionaryType::MovementType,
            "inventory_gain",
            "盘盈入库",
            80,
        ),
        (
            DictionaryType::MovementType,
            "inventory_loss",
            "盘亏出库",
            90,
        ),
        (DictionaryType::Currency, "CNY", "人民币", 0),
        (DictionaryType::PriceLevel, "wholesale_1", "一级批发", 0),
        (DictionaryType::PriceLevel, "wholesale_2", "二级批发", 10),
        (DictionaryType::PriceLevel, "retail", "零售", 20),
    ];
    entries
        .into_iter()
        .map(|(dictionary_type, code, name, sort_order)| {
            DictionaryEntry::new(
                tenant_id,
                dictionary_type,
                code.into(),
                name.into(),
                sort_order,
            )
            .expect("内置基础字典必须通过领域校验")
        })
        .collect()
}

/// 创建租户时写入的系统参数；仅保存配置，不替代对应业务引擎。
pub fn default_system_settings(
    tenant_id: TenantId,
    updated_by: Option<UserId>,
) -> Vec<SystemSetting> {
    let now = Utc::now();
    [
        (
            "inventory.costing_method",
            serde_json::json!("moving_average"),
            Some("默认成本核算参数；当前尚未接入完整成本核算引擎"),
        ),
        (
            CHECK_FREEZE_MODE_SETTING_KEY,
            serde_json::json!("strict"),
            Some("盘点冻结策略：strict 冻结同批次其他作业；snapshot 允许作业并在执行前重算快照"),
        ),
        (
            CHECK_GAIN_COST_METHOD_SETTING_KEY,
            serde_json::json!("average"),
            Some("盘盈成本：average 当前正库存均价；last_receipt 同批次最近非盘点入库价；specified 明细单价"),
        ),
        (
            "stock.expiry.warning_days",
            serde_json::json!(30),
            Some("效期提前预警天数（1-3650）；已过期批次始终预警"),
        ),
        (
            FOOD_EXTENSION_SETTING_KEY,
            serde_json::json!(false),
            Some("食品行业可选扩展开关，默认关闭"),
        ),
        (
            "document.number.purchase_order",
            serde_json::json!("PO{date:yyyyMMdd}{sequence:6}"),
            Some("采购订单编号规则模板"),
        ),
        (
            "document.number.sales_order",
            serde_json::json!("SO{date:yyyyMMdd}{sequence:6}"),
            Some("销售订单编号规则模板"),
        ),
        (
            "print.template.default",
            serde_json::json!({"name": "默认模板", "page_size": "A4", "orientation": "portrait"}),
            Some("默认打印模板基础配置"),
        ),
        (
            "system.timezone",
            serde_json::json!("Asia/Shanghai"),
            Some("全局时区设置，默认北京时间（UTC+8）"),
        ),
    ]
    .into_iter()
    .map(|(setting_key, value, description)| SystemSetting {
        id: Uuid::now_v7(),
        tenant_id,
        setting_key: setting_key.into(),
        value,
        description: description.map(str::to_string),
        updated_by,
        created_at: now,
        updated_at: now,
    })
    .collect()
}

fn validate_code(value: &str, label: &str) -> Result<(), DomainError> {
    let length = value.trim().chars().count();
    if !(1..=64).contains(&length) {
        return Err(DomainError::validation(format!(
            "{label}长度必须为 1 到 64 个字符"
        )));
    }
    Ok(())
}

fn validate_length(value: &str, label: &str, max: usize) -> Result<(), DomainError> {
    if value.trim().is_empty() || value.trim().chars().count() > max {
        return Err(DomainError::validation(format!(
            "{label}长度必须为 1 到 {max} 个字符"
        )));
    }
    Ok(())
}

fn validate_optional_length(
    value: &Option<String>,
    label: &str,
    max: usize,
) -> Result<(), DomainError> {
    if value
        .as_ref()
        .is_some_and(|value| value.chars().count() > max)
    {
        return Err(DomainError::validation(format!(
            "{label}长度不能超过 {max} 个字符"
        )));
    }
    Ok(())
}

fn normalize_optional(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn company_profile_normalizes_optional_fields_and_validates_name() {
        let mut company = CompanyProfile::new(TenantId::new(), "示例公司".into()).unwrap();
        company
            .update(CompanyProfileChanges {
                name: "  示例公司  ".into(),
                short_name: Some(" 示例 ".into()),
                unified_social_credit_code: Some("  ".into()),
                contact_name: Some(" 联系人 ".into()),
                invoice_title: Some(" 示例公司 ".into()),
                tax_number: Some(" 91310000EXAMPLE0001 ".into()),
                invoice_address: Some(" 上海市示例路 1 号 ".into()),
                invoice_phone: Some(" 021-00000000 ".into()),
                invoice_email: Some(" invoice@example.com ".into()),
                bank_name: Some(" 示例银行 ".into()),
                bank_account_name: Some(" 示例公司 ".into()),
                bank_account_no: Some(" 6222000000000000000 ".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(company.name, "示例公司");
        assert_eq!(company.short_name.as_deref(), Some("示例"));
        assert_eq!(company.unified_social_credit_code, None);
        assert_eq!(company.contact_name.as_deref(), Some("联系人"));
        assert_eq!(company.invoice_title.as_deref(), Some("示例公司"));
        assert_eq!(company.tax_number.as_deref(), Some("91310000EXAMPLE0001"));
        assert_eq!(
            company.bank_account_no.as_deref(),
            Some("6222000000000000000")
        );
        assert!(
            company
                .update(CompanyProfileChanges {
                    name: "  ".into(),
                    ..Default::default()
                })
                .is_err()
        );
        assert!(
            company
                .update(CompanyProfileChanges {
                    name: "示例公司".into(),
                    short_name: Some("简".repeat(101)),
                    ..Default::default()
                })
                .is_err()
        );
    }

    #[test]
    fn tenant_defaults_cover_common_dictionaries_and_safe_settings() {
        let tenant_id = TenantId::new();
        let dictionaries = default_dictionary_entries(tenant_id);
        assert_eq!(dictionaries.len(), 19);
        assert!(dictionaries.iter().any(|entry| {
            entry.dictionary_type == DictionaryType::Currency
                && entry.code == "CNY"
                && entry.name == "人民币"
        }));
        assert!(dictionaries.iter().any(|entry| {
            entry.dictionary_type == DictionaryType::MovementType && entry.code == "inventory_loss"
        }));

        let settings = default_system_settings(tenant_id, None);
        assert_eq!(settings.len(), 9);
        for setting in &settings {
            setting.validate().unwrap();
        }
        let food = settings
            .iter()
            .find(|setting| setting.setting_key == FOOD_EXTENSION_SETTING_KEY)
            .unwrap();
        assert_eq!(food.value, serde_json::json!(false));
    }

    #[test]
    fn count_policy_settings_accept_only_supported_values() {
        let tenant_id = TenantId::new();
        let now = Utc::now();
        let mut setting = SystemSetting {
            id: Uuid::now_v7(),
            tenant_id,
            setting_key: CHECK_FREEZE_MODE_SETTING_KEY.into(),
            value: serde_json::json!("snapshot"),
            description: None,
            updated_by: None,
            created_at: now,
            updated_at: now,
        };
        setting.validate().unwrap();
        setting.value = serde_json::json!("invalid");
        assert!(setting.validate().is_err());
        setting.value = serde_json::json!(true);
        assert!(setting.validate().is_err());

        setting.setting_key = CHECK_GAIN_COST_METHOD_SETTING_KEY.into();
        for method in ["average", "last_receipt", "specified"] {
            setting.value = serde_json::json!(method);
            setting.validate().unwrap();
        }
        setting.value = serde_json::json!("fifo");
        assert!(setting.validate().is_err());
    }

    #[test]
    fn costing_method_setting_accepts_all_ledger_methods() {
        let now = Utc::now();
        let mut setting = SystemSetting {
            id: Uuid::now_v7(),
            tenant_id: TenantId::new(),
            setting_key: CostingMethod::SETTING_KEY.into(),
            value: serde_json::json!("moving_average"),
            description: None,
            updated_by: None,
            created_at: now,
            updated_at: now,
        };
        for method in ["moving_average", "monthly_average", "fifo", "specific"] {
            setting.value = serde_json::json!(method);
            setting.validate().unwrap();
        }
        for invalid in [
            serde_json::json!("average"),
            serde_json::json!(1),
            serde_json::json!(true),
        ] {
            setting.value = invalid;
            assert!(setting.validate().is_err());
        }
    }

    #[test]
    fn expiry_warning_days_are_bounded_integers() {
        let mut setting = SystemSetting {
            id: Uuid::now_v7(),
            tenant_id: TenantId::new(),
            setting_key: "stock.expiry.warning_days".into(),
            value: serde_json::json!(30),
            description: None,
            updated_by: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        setting.validate().unwrap();
        setting.value = serde_json::json!("3650");
        setting.validate().unwrap();
        for invalid in [
            serde_json::json!(0),
            serde_json::json!(3651),
            serde_json::json!(1.5),
            serde_json::json!("not-a-number"),
            serde_json::json!(true),
        ] {
            setting.value = invalid;
            assert!(setting.validate().is_err());
        }
    }

    #[test]
    fn employee_requires_at_least_one_business_role() {
        let error = Employee::new(
            TenantId::new(),
            None,
            "E-001".into(),
            "业务员".into(),
            Vec::new(),
            None,
        )
        .unwrap_err();
        assert!(error.to_string().contains("业务角色"));
    }
}
