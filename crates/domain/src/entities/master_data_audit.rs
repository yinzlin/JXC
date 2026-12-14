use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{TenantId, UserId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MasterDataAuditOperation {
    Create,
    Update,
    Deactivate,
    Activate,
    Merge,
    Bind,
    Delete,
}

impl MasterDataAuditOperation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
            Self::Deactivate => "deactivate",
            Self::Activate => "activate",
            Self::Merge => "merge",
            Self::Bind => "bind",
            Self::Delete => "delete",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "create" => Self::Create,
            "update" => Self::Update,
            "deactivate" => Self::Deactivate,
            "activate" => Self::Activate,
            "merge" => Self::Merge,
            "bind" => Self::Bind,
            "delete" => Self::Delete,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MasterDataAuditTargetType {
    Goods,
    Sku,
    Product,
    ProductBarcode,
    ProductAlias,
    ProductPartnerLink,
    PriceStrategy,
    ProductScaleCode,
}

impl MasterDataAuditTargetType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Goods => "goods",
            Self::Sku => "sku",
            Self::Product => "product",
            Self::ProductBarcode => "product_barcode",
            Self::ProductAlias => "product_alias",
            Self::ProductPartnerLink => "product_partner_link",
            Self::PriceStrategy => "price_strategy",
            Self::ProductScaleCode => "product_scale_code",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "goods" => Self::Goods,
            "sku" => Self::Sku,
            "product" => Self::Product,
            "product_barcode" => Self::ProductBarcode,
            "product_alias" => Self::ProductAlias,
            "product_partner_link" => Self::ProductPartnerLink,
            "price_strategy" => Self::PriceStrategy,
            "product_scale_code" => Self::ProductScaleCode,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasterDataAuditFieldChange {
    pub field: String,
    pub before: Value,
    pub after: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasterDataAuditLog {
    pub id: uuid::Uuid,
    pub tenant_id: TenantId,
    pub operator_user_id: Option<UserId>,
    pub operator_name: Option<String>,
    pub operate_type: MasterDataAuditOperation,
    pub target_type: MasterDataAuditTargetType,
    pub target_id: uuid::Uuid,
    pub diff: Vec<MasterDataAuditFieldChange>,
    pub idempotency_key: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// 只保留实际变化的字段；调用方负责在业务事务内写入。
pub fn goods_audit_values(goods: &crate::Goods) -> serde_json::Map<String, Value> {
    let mut value = serde_json::to_value(goods).expect("Goods serialization cannot fail");
    let values = value.as_object_mut().expect("Goods is an object");
    values.remove("created_at");
    values.remove("updated_at");
    // 单位名称来自 JOIN，不是 goods 表字段；单位 ID 变化已能表达关联变化。
    values.remove("base_unit_name");
    if let Some(Value::Object(flags)) = values.remove("flags") {
        for (field, value) in flags {
            values.insert(field, value);
        }
    }
    values.remove("image_url");
    values.insert(
        "image_url".into(),
        image_audit_value(goods.image_url.as_deref()),
    );
    values.clone()
}

pub fn sku_audit_values(sku: &crate::Sku) -> serde_json::Map<String, Value> {
    let mut value = serde_json::to_value(sku).expect("Sku serialization cannot fail");
    let values = value.as_object_mut().expect("Sku is an object");
    values.remove("created_at");
    values.remove("updated_at");
    // unit_name 同样来自 JOIN，skus 表只保存 unit_id。
    values.remove("unit_name");
    values.clone()
}

pub fn sanitize_image_audit_value(value: Value) -> Value {
    match value {
        Value::String(value) => image_audit_value(Some(&value)),
        other => other,
    }
}

fn image_audit_value(image_url: Option<&str>) -> Value {
    match image_url.map(str::trim).filter(|value| !value.is_empty()) {
        None => Value::Null,
        Some(value) if value.starts_with("data:") => Value::String(format!(
            "[已设置；数据图片 {} 字节，SHA-256 {}]",
            value.len(),
            short_digest(value.as_bytes())
        )),
        Some(value) => Value::String(format!(
            "[已设置；SHA-256 {}]",
            short_digest(value.as_bytes())
        )),
    }
}

fn short_digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};

    let digest = Sha256::digest(bytes);
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_diffs_never_contain_source_and_distinguish_replacements() {
        let before = image_audit_value(Some("data:image/png;base64, FIRST_SECRET"));
        let after = image_audit_value(Some("data:image/png;base64, SECOND_SECRET"));
        assert_ne!(before, after);
        assert!(!before.to_string().contains("SECRET"));
        assert_eq!(image_audit_value(Some("  ")), Value::Null);
        assert_eq!(image_audit_value(None), Value::Null);
    }
}

/// 将实体序列化为可比较字段；调用方负责剔除时间戳和脱敏大字段。
pub fn audit_entity_values<T: Serialize>(
    entity: &T,
    removed_fields: &[&str],
) -> serde_json::Map<String, Value> {
    let mut value = serde_json::to_value(entity).expect("master data serialization cannot fail");
    let values = value.as_object_mut().expect("master data must be object");
    for field in removed_fields {
        values.remove(*field);
    }
    for nested in ["flags", "attributes"] {
        if let Some(Value::Object(fields)) = values.remove(nested) {
            for (field, value) in fields {
                values.insert(field, value);
            }
        }
    }
    values.clone()
}

pub fn changed_fields(
    before: &serde_json::Map<String, Value>,
    after: &serde_json::Map<String, Value>,
) -> Vec<MasterDataAuditFieldChange> {
    let mut fields = std::collections::BTreeSet::new();
    fields.extend(before.keys().cloned());
    fields.extend(after.keys().cloned());
    fields
        .into_iter()
        .filter_map(|field| {
            let old = before.get(&field).unwrap_or(&Value::Null);
            let new = after.get(&field).unwrap_or(&Value::Null);
            (old != new).then(|| MasterDataAuditFieldChange {
                field,
                before: old.clone(),
                after: new.clone(),
            })
        })
        .collect()
}
