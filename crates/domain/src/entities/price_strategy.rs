use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{DomainError, PartnerId, PartnerRole, PriceStrategyId, ProductId, TenantId};

/// 价格策略类型：进价策略 / 售价策略
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceStrategyKind {
    /// 进价策略：某供应商对某商品的供货价
    Purchase,
    /// 售价策略：某客户/采购单位对某商品的售价
    Sales,
}

impl PriceStrategyKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Purchase => "purchase",
            Self::Sales => "sales",
        }
    }

    pub fn parse_code(value: &str) -> Option<Self> {
        match value {
            "purchase" => Some(Self::Purchase),
            "sales" => Some(Self::Sales),
            _ => None,
        }
    }
}

/// 价格策略实体：某时间段某往来单位对某商品的约定价格
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PriceStrategy {
    pub id: PriceStrategyId,
    pub tenant_id: TenantId,
    pub kind: PriceStrategyKind,
    pub product_id: ProductId,
    /// 旧商品已绑定默认 SKU 时指向新 SKU；未绑定前为空，继续使用 product_id。
    pub sku_id: Option<crate::SkuId>,
    /// 具体往来单位（None 表示对该角色下所有往来单位生效）
    pub partner_id: Option<PartnerId>,
    /// 往来单位角色（如供应商/客户）
    pub partner_role: Option<PartnerRole>,
    /// 约定价格
    pub price: Decimal,
    /// 生效起始日期
    pub effective_from: DateTime<Utc>,
    /// 生效结束日期（None 表示长期有效）
    pub effective_to: Option<DateTime<Utc>>,
    pub remark: Option<String>,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl PriceStrategy {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tenant_id: TenantId,
        kind: PriceStrategyKind,
        product_id: ProductId,
        partner_id: Option<PartnerId>,
        partner_role: Option<PartnerRole>,
        price: Decimal,
        effective_from: DateTime<Utc>,
        effective_to: Option<DateTime<Utc>>,
        remark: Option<String>,
    ) -> Result<Self, DomainError> {
        if !price.is_sign_positive() {
            return Err(DomainError::validation("价格必须为正数"));
        }
        if let Some(to) = effective_to
            && to < effective_from
        {
            return Err(DomainError::validation("生效结束日期不能早于起始日期"));
        }
        if partner_id.is_none() && partner_role.is_none() {
            return Err(DomainError::validation("必须指定具体往来单位或关系角色"));
        }
        let now = Utc::now();
        Ok(Self {
            id: PriceStrategyId::new(),
            tenant_id,
            kind,
            product_id,
            sku_id: None,
            partner_id,
            partner_role,
            price,
            effective_from,
            effective_to,
            remark: remark
                .map(|r| r.trim().to_string())
                .filter(|r| !r.is_empty()),
            active: true,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update(
        &mut self,
        price: Decimal,
        effective_from: DateTime<Utc>,
        effective_to: Option<DateTime<Utc>>,
        remark: Option<String>,
        active: bool,
    ) -> Result<(), DomainError> {
        if !price.is_sign_positive() {
            return Err(DomainError::validation("价格必须为正数"));
        }
        if let Some(to) = effective_to
            && to < effective_from
        {
            return Err(DomainError::validation("生效结束日期不能早于起始日期"));
        }
        self.price = price;
        self.effective_from = effective_from;
        self.effective_to = effective_to;
        self.remark = remark
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty());
        self.active = active;
        self.updated_at = Utc::now();
        Ok(())
    }
}
