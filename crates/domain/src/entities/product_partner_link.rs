use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    DomainError, GoodsId, PartnerId, PartnerRole, ProductId, ProductPartnerLinkId, TenantId,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductPartnerLink {
    pub id: ProductPartnerLinkId,
    pub tenant_id: TenantId,
    pub product_id: ProductId,
    /// 旧商品已绑定物料时指向新物料；未绑定前为空，继续使用 product_id。
    pub goods_id: Option<GoodsId>,
    /// 为空表示该别名对整个角色生效（不限具体往来单位）。
    pub partner_id: Option<PartnerId>,
    pub partner_role: PartnerRole,
    pub product_name: Option<String>,
    pub product_code: Option<String>,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl ProductPartnerLink {
    pub fn new(
        tenant_id: TenantId,
        product_id: ProductId,
        partner_id: Option<PartnerId>,
        partner_role: PartnerRole,
        product_name: Option<String>,
        product_code: Option<String>,
    ) -> Result<Self, DomainError> {
        let product_name = normalize_optional(product_name, 200, "往来单位商品名称")?;
        let product_code = normalize_optional(product_code, 64, "往来单位商品编码")?;
        let now = Utc::now();
        Ok(Self {
            id: ProductPartnerLinkId::new(),
            tenant_id,
            product_id,
            goods_id: None,
            partner_id,
            partner_role,
            product_name,
            product_code,
            active: true,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update(
        &mut self,
        product_name: Option<String>,
        product_code: Option<String>,
        active: bool,
    ) -> Result<(), DomainError> {
        self.product_name = normalize_optional(product_name, 200, "往来单位商品名称")?;
        self.product_code = normalize_optional(product_code, 64, "往来单位商品编码")?;
        self.active = active;
        self.updated_at = Utc::now();
        Ok(())
    }
}

fn normalize_optional(
    value: Option<String>,
    max_len: usize,
    label: &str,
) -> Result<Option<String>, DomainError> {
    value
        .map(|value| {
            let value = value.trim().to_string();
            if value.len() > max_len {
                return Err(DomainError::validation(format!(
                    "{label} 长度不能超过 {max_len}"
                )));
            }
            Ok(value)
        })
        .transpose()
        .map(|value| value.filter(|value| !value.is_empty()))
}
