use std::str::FromStr;

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{AttributeDefinitionId, DomainError, GoodsAttributeValueId, GoodsId, TenantId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttributeValueType {
    Text,
    Integer,
    Decimal,
    Boolean,
    Date,
}

impl AttributeValueType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Integer => "integer",
            Self::Decimal => "decimal",
            Self::Boolean => "boolean",
            Self::Date => "date",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "text" => Some(Self::Text),
            "integer" => Some(Self::Integer),
            "decimal" => Some(Self::Decimal),
            "boolean" => Some(Self::Boolean),
            "date" => Some(Self::Date),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttributeDefinitionStatus {
    Draft,
    Active,
    Disabled,
}

impl AttributeDefinitionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "draft" => Some(Self::Draft),
            "active" => Some(Self::Active),
            "disabled" => Some(Self::Disabled),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AttributeDefinition {
    pub id: AttributeDefinitionId,
    pub tenant_id: TenantId,
    pub code: String,
    pub name: String,
    pub value_type: AttributeValueType,
    pub version: String,
    pub status: AttributeDefinitionStatus,
    pub effective_from: DateTime<Utc>,
    pub effective_to: Option<DateTime<Utc>>,
    pub max_length: Option<i32>,
    pub options: Vec<String>,
    pub industry_code: Option<String>,
    pub remark: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl AttributeDefinition {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tenant_id: TenantId,
        code: String,
        name: String,
        value_type: AttributeValueType,
        version: String,
        effective_from: DateTime<Utc>,
        effective_to: Option<DateTime<Utc>>,
        max_length: Option<i32>,
        options: Vec<String>,
        industry_code: Option<String>,
        remark: Option<String>,
    ) -> Result<Self, DomainError> {
        let code = normalize_code(code)?;
        let name = normalize_name(name)?;
        let version = normalize_version(version)?;
        validate_period(effective_from, effective_to)?;
        let max_length = validate_max_length(max_length, value_type)?;
        let options = normalize_options(options)?;
        let industry_code = normalize_short(industry_code, 32, "行业标识")?;
        let remark = normalize_optional_long(remark, 500, "备注")?;
        let now = Utc::now();
        Ok(Self {
            id: AttributeDefinitionId::new(),
            tenant_id,
            code,
            name,
            value_type,
            version,
            status: AttributeDefinitionStatus::Draft,
            effective_from,
            effective_to,
            max_length,
            options,
            industry_code,
            remark,
            created_at: now,
            updated_at: now,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        name: String,
        version: String,
        status: AttributeDefinitionStatus,
        effective_from: DateTime<Utc>,
        effective_to: Option<DateTime<Utc>>,
        max_length: Option<i32>,
        options: Vec<String>,
        industry_code: Option<String>,
        remark: Option<String>,
    ) -> Result<(), DomainError> {
        let name = normalize_name(name)?;
        let version = normalize_version(version)?;
        validate_period(effective_from, effective_to)?;
        let max_length = validate_max_length(max_length, self.value_type)?;
        let options = normalize_options(options)?;
        let industry_code = normalize_short(industry_code, 32, "行业标识")?;
        let remark = normalize_optional_long(remark, 500, "备注")?;
        self.name = name;
        self.version = version;
        self.status = status;
        self.effective_from = effective_from;
        self.effective_to = effective_to;
        self.max_length = max_length;
        self.options = options;
        self.industry_code = industry_code;
        self.remark = remark;
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn validate_value(&self, value: &str, at: DateTime<Utc>) -> Result<String, DomainError> {
        if self.status != AttributeDefinitionStatus::Active {
            return Err(DomainError::validation("属性定义未启用"));
        }
        if at < self.effective_from || self.effective_to.is_some_and(|to| at > to) {
            return Err(DomainError::validation("属性定义不在生效期内"));
        }
        let value = value.trim();
        if value.is_empty() {
            return Err(DomainError::validation("属性值不能为空"));
        }
        let length = value.chars().count() as i32;
        if let Some(max) = self.max_length
            && length > max
        {
            return Err(DomainError::validation(format!(
                "属性值长度不能超过 {max} 个字符"
            )));
        }
        let normalized = match self.value_type {
            AttributeValueType::Text => value.to_string(),
            AttributeValueType::Integer => i64::from_str(value)
                .map_err(|_| DomainError::validation("属性值必须是整数"))?
                .to_string(),
            AttributeValueType::Decimal => Decimal::from_str(value)
                .map_err(|_| DomainError::validation("属性值必须是十进制数"))?
                .normalize()
                .to_string(),
            AttributeValueType::Boolean => match value.to_ascii_lowercase().as_str() {
                "true" | "1" => "true".to_string(),
                "false" | "0" => "false".to_string(),
                _ => return Err(DomainError::validation("属性值必须是布尔值")),
            },
            AttributeValueType::Date => NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .map_err(|_| DomainError::validation("属性值必须是 YYYY-MM-DD 日期"))?
                .to_string(),
        };
        if !self.options.is_empty() && !self.options.iter().any(|option| option == &normalized) {
            return Err(DomainError::validation("属性值不在可选项范围内"));
        }
        Ok(normalized)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoodsAttributeValue {
    pub id: GoodsAttributeValueId,
    pub tenant_id: TenantId,
    pub goods_id: GoodsId,
    pub definition_id: AttributeDefinitionId,
    pub value: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl GoodsAttributeValue {
    pub fn new(
        tenant_id: TenantId,
        goods_id: GoodsId,
        definition: &AttributeDefinition,
        value: &str,
        at: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        let value = definition.validate_value(value, at)?;
        let now = Utc::now();
        Ok(Self {
            id: GoodsAttributeValueId::new(),
            tenant_id,
            goods_id,
            definition_id: definition.id,
            value,
            created_at: now,
            updated_at: now,
        })
    }
}

fn normalize_code(value: String) -> Result<String, DomainError> {
    let value = value.trim().to_uppercase();
    if !(1..=64).contains(&value.chars().count()) {
        return Err(DomainError::validation("属性编码必须为 1–64 个字符"));
    }
    Ok(value)
}

fn normalize_name(value: String) -> Result<String, DomainError> {
    let value = value.trim().to_string();
    if !(1..=128).contains(&value.chars().count()) {
        return Err(DomainError::validation("属性名称必须为 1–128 个字符"));
    }
    Ok(value)
}

fn normalize_version(value: String) -> Result<String, DomainError> {
    let value = value.trim().to_string();
    if !(1..=32).contains(&value.chars().count()) {
        return Err(DomainError::validation("属性版本必须为 1–32 个字符"));
    }
    Ok(value)
}

fn normalize_short(
    value: Option<String>,
    max: usize,
    label: &str,
) -> Result<Option<String>, DomainError> {
    let value = value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    if value
        .as_ref()
        .is_some_and(|value| value.chars().count() > max)
    {
        return Err(DomainError::validation(format!(
            "{label}不能超过 {max} 个字符"
        )));
    }
    Ok(value)
}

fn normalize_optional_long(
    value: Option<String>,
    max: usize,
    label: &str,
) -> Result<Option<String>, DomainError> {
    normalize_short(value, max, label)
}

fn normalize_options(value: Vec<String>) -> Result<Vec<String>, DomainError> {
    let value: Vec<String> = value
        .into_iter()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect();
    if value.len() > 100 {
        return Err(DomainError::validation("属性可选项不能超过 100 个"));
    }
    if value.iter().any(|value| value.chars().count() > 200) {
        return Err(DomainError::validation("属性可选项不能超过 200 个字符"));
    }
    Ok(value)
}

fn validate_max_length(
    max: Option<i32>,
    value_type: AttributeValueType,
) -> Result<Option<i32>, DomainError> {
    match max {
        Some(max) if !(1..=1000).contains(&max) => {
            Err(DomainError::validation("属性最大长度必须在 1 到 1000 之间"))
        }
        Some(_) if value_type != AttributeValueType::Text => {
            Err(DomainError::validation("非文本属性不需要设置最大长度"))
        }
        other => Ok(other),
    }
}

fn validate_period(
    effective_from: DateTime<Utc>,
    effective_to: Option<DateTime<Utc>>,
) -> Result<(), DomainError> {
    if effective_to.is_some_and(|to| to < effective_from) {
        return Err(DomainError::validation("属性生效结束日期不能早于起始日期"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn definition(value_type: AttributeValueType, max_length: Option<i32>) -> AttributeDefinition {
        let mut definition = AttributeDefinition::new(
            TenantId::new(),
            "SHELF_LIFE".into(),
            "保质期".into(),
            value_type,
            "v1".into(),
            Utc::now() - chrono::Duration::days(1),
            None,
            max_length,
            Vec::new(),
            Some("food".into()),
            None,
        )
        .unwrap();
        definition.status = AttributeDefinitionStatus::Active;
        definition
    }

    #[test]
    fn value_validation_is_typed_and_length_bounded() {
        let text = definition(AttributeValueType::Text, Some(4));
        assert_eq!(text.validate_value("  AB  ", Utc::now()).unwrap(), "AB");
        assert!(text.validate_value("ABCDE", Utc::now()).is_err());

        let integer = definition(AttributeValueType::Integer, None);
        assert_eq!(integer.validate_value("12", Utc::now()).unwrap(), "12");
        assert!(integer.validate_value("1.2", Utc::now()).is_err());

        let boolean = definition(AttributeValueType::Boolean, None);
        assert_eq!(boolean.validate_value("TRUE", Utc::now()).unwrap(), "true");
        assert!(boolean.validate_value("yes", Utc::now()).is_err());
    }

    #[test]
    fn inactive_or_out_of_period_definition_rejects_values() {
        let mut definition = definition(AttributeValueType::Text, None);
        definition.status = AttributeDefinitionStatus::Draft;
        assert!(definition.validate_value("x", Utc::now()).is_err());
        definition.status = AttributeDefinitionStatus::Active;
        definition.effective_from = Utc::now() + chrono::Duration::days(1);
        assert!(definition.validate_value("x", Utc::now()).is_err());
    }

    #[test]
    fn goods_attribute_value_only_accepts_active_definition() {
        let definition = definition(AttributeValueType::Text, None);
        let value = GoodsAttributeValue::new(
            TenantId::new(),
            GoodsId::from(Uuid::now_v7()),
            &definition,
            "冷藏",
            Utc::now(),
        )
        .unwrap();
        assert_eq!(value.value, "冷藏");
    }
}
