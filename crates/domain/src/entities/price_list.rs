use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{
    DomainError, OrderPriceSnapshotId, PartnerId, PartnerRole, PriceListId, PriceListItemId, SkuId,
    TenantId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceListKind {
    Purchase,
    Sales,
}

impl PriceListKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Purchase => "purchase",
            Self::Sales => "sales",
        }
    }

    pub fn parse_code(value: &str) -> Option<Self> {
        match value.trim() {
            "purchase" => Some(Self::Purchase),
            "sales" => Some(Self::Sales),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceSource {
    Input,
    PriceList,
}

impl PriceSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::PriceList => "price_list",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "input" => Some(Self::Input),
            "price_list" => Some(Self::PriceList),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PriceList {
    pub id: PriceListId,
    pub tenant_id: TenantId,
    pub code: String,
    pub name: String,
    pub kind: PriceListKind,
    pub partner_id: Option<PartnerId>,
    pub partner_role: Option<PartnerRole>,
    pub channel: Option<String>,
    pub priority: i32,
    pub effective_from: DateTime<Utc>,
    pub effective_to: Option<DateTime<Utc>>,
    pub active: bool,
    pub remark: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl PriceList {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tenant_id: TenantId,
        code: String,
        name: String,
        kind: PriceListKind,
        partner_id: Option<PartnerId>,
        partner_role: Option<PartnerRole>,
        channel: Option<String>,
        priority: i32,
        effective_from: DateTime<Utc>,
        effective_to: Option<DateTime<Utc>>,
        remark: Option<String>,
    ) -> Result<Self, DomainError> {
        let code = code.trim().to_string();
        let name = name.trim().to_string();
        if !(1..=64).contains(&code.chars().count()) {
            return Err(DomainError::validation("价格表编码必须为 1–64 个字符"));
        }
        if !(1..=128).contains(&name.chars().count()) {
            return Err(DomainError::validation("价格表名称必须为 1–128 个字符"));
        }
        if !(-100_000..=100_000).contains(&priority) {
            return Err(DomainError::validation(
                "价格表优先级必须在 -100000 到 100000 之间",
            ));
        }
        if effective_to.is_some_and(|to| to < effective_from) {
            return Err(DomainError::validation(
                "价格表生效结束日期不能早于起始日期",
            ));
        }
        let channel = channel
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        if channel
            .as_ref()
            .is_some_and(|value| value.chars().count() > 64)
        {
            return Err(DomainError::validation("渠道名称不能超过 64 个字符"));
        }
        let remark = remark
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        if remark
            .as_ref()
            .is_some_and(|value| value.chars().count() > 1000)
        {
            return Err(DomainError::validation("备注不能超过 1000 个字符"));
        }
        let now = Utc::now();
        Ok(Self {
            id: PriceListId::new(),
            tenant_id,
            code,
            name,
            kind,
            partner_id,
            partner_role,
            channel,
            priority,
            effective_from,
            effective_to,
            active: true,
            remark,
            created_at: now,
            updated_at: now,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        name: String,
        partner_id: Option<PartnerId>,
        partner_role: Option<PartnerRole>,
        channel: Option<String>,
        priority: i32,
        effective_from: DateTime<Utc>,
        effective_to: Option<DateTime<Utc>>,
        remark: Option<String>,
        active: bool,
    ) -> Result<(), DomainError> {
        let name = name.trim().to_string();
        if !(1..=128).contains(&name.chars().count()) {
            return Err(DomainError::validation("价格表名称必须为 1–128 个字符"));
        }
        if !(-100_000..=100_000).contains(&priority) {
            return Err(DomainError::validation(
                "价格表优先级必须在 -100000 到 100000 之间",
            ));
        }
        if effective_to.is_some_and(|to| to < effective_from) {
            return Err(DomainError::validation(
                "价格表生效结束日期不能早于起始日期",
            ));
        }
        let channel = channel
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        if channel
            .as_ref()
            .is_some_and(|value| value.chars().count() > 64)
        {
            return Err(DomainError::validation("渠道名称不能超过 64 个字符"));
        }
        self.name = name;
        self.partner_id = partner_id;
        self.partner_role = partner_role;
        self.channel = channel;
        self.priority = priority;
        self.effective_from = effective_from;
        self.effective_to = effective_to;
        self.remark = remark
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        self.active = active;
        self.updated_at = Utc::now();
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PriceListItem {
    pub id: PriceListItemId,
    pub tenant_id: TenantId,
    pub price_list_id: PriceListId,
    pub sku_id: SkuId,
    pub price: Decimal,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl PriceListItem {
    pub fn new(
        tenant_id: TenantId,
        price_list_id: PriceListId,
        sku_id: SkuId,
        price: Decimal,
    ) -> Result<Self, DomainError> {
        if price <= Decimal::ZERO {
            return Err(DomainError::validation("价格必须大于 0"));
        }
        if price.scale() > 6 {
            return Err(DomainError::validation("价格最多保留 6 位小数"));
        }
        let now = Utc::now();
        Ok(Self {
            id: PriceListItemId::new(),
            tenant_id,
            price_list_id,
            sku_id,
            price,
            created_at: now,
            updated_at: now,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PriceListQuery {
    pub tenant_id: TenantId,
    pub kind: PriceListKind,
    pub sku_id: SkuId,
    pub partner_id: PartnerId,
    pub partner_role: PartnerRole,
    pub channel: Option<String>,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PriceCandidate {
    pub list_id: PriceListId,
    pub code: String,
    pub name: String,
    pub partner_id: Option<PartnerId>,
    pub partner_role: Option<PartnerRole>,
    pub channel: Option<String>,
    pub priority: i32,
    pub effective_from: DateTime<Utc>,
    pub price: Decimal,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PriceResolution {
    pub price: Decimal,
    pub source: PriceSource,
    pub price_list_id: Option<PriceListId>,
    pub price_list_code: Option<String>,
    pub price_list_name: Option<String>,
    pub priority: i32,
    pub rule: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderPriceSnapshot {
    pub id: OrderPriceSnapshotId,
    pub tenant_id: TenantId,
    pub order_type: PriceListKind,
    pub order_id: uuid::Uuid,
    pub line_id: uuid::Uuid,
    pub source: PriceSource,
    pub price_list_id: Option<PriceListId>,
    pub price_list_code: Option<String>,
    pub price_list_name: Option<String>,
    pub rule: Option<String>,
    pub resolved_price: Decimal,
    pub resolved_at: DateTime<Utc>,
}

pub struct PriceResolver;

impl PriceResolver {
    pub fn resolve(
        candidates: Vec<PriceCandidate>,
        at: DateTime<Utc>,
        requested_price: Decimal,
    ) -> Result<PriceResolution, DomainError> {
        let mut candidates: Vec<PriceCandidate> = candidates
            .into_iter()
            .filter(|candidate| candidate.effective_from <= at)
            .collect();
        if candidates.is_empty() {
            return Ok(PriceResolution {
                price: requested_price,
                source: PriceSource::Input,
                price_list_id: None,
                price_list_code: None,
                price_list_name: None,
                priority: 0,
                rule: "input".into(),
            });
        }
        candidates.sort_by(|left, right| {
            right
                .priority
                .cmp(&left.priority)
                .then_with(|| Self::specificity(right).cmp(&Self::specificity(left)))
                .then_with(|| right.effective_from.cmp(&left.effective_from))
                .then_with(|| left.code.cmp(&right.code))
                .then_with(|| left.list_id.cmp(&right.list_id))
        });
        let best = candidates.first().expect("候选非空");
        if let Some(second) = candidates.get(1)
            && best.priority == second.priority
            && Self::specificity(best) == Self::specificity(second)
            && best.effective_from == second.effective_from
            && best.price != second.price
        {
            return Err(DomainError::conflict(format!(
                "价格表 {} 与 {} 命中条件相同但价格不同，请调整优先级或生效期",
                best.code, second.code
            )));
        }
        Ok(PriceResolution {
            price: best.price,
            source: PriceSource::PriceList,
            price_list_id: Some(best.list_id),
            price_list_code: Some(best.code.clone()),
            price_list_name: Some(best.name.clone()),
            priority: best.priority,
            rule: Self::rule(best),
        })
    }

    fn specificity(candidate: &PriceCandidate) -> u8 {
        if candidate.partner_id.is_some() {
            4
        } else if candidate.partner_role.is_some() && candidate.channel.is_some() {
            3
        } else if candidate.partner_role.is_some() || candidate.channel.is_some() {
            2
        } else {
            1
        }
    }

    fn rule(candidate: &PriceCandidate) -> String {
        let scope = if candidate.partner_id.is_some() {
            "partner"
        } else if candidate.partner_role.is_some() && candidate.channel.is_some() {
            "role_channel"
        } else if candidate.partner_role.is_some() {
            "role"
        } else if candidate.channel.is_some() {
            "channel"
        } else {
            "all"
        };
        format!(
            "{scope}:priority={}:since={}",
            candidate.priority,
            candidate.effective_from.date_naive()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn candidate(code: &str, priority: i32, price: &str, partner: bool) -> PriceCandidate {
        PriceCandidate {
            list_id: PriceListId::from(Uuid::from_u128(code.len() as u128 + priority as u128)),
            code: code.into(),
            name: code.into(),
            partner_id: partner.then(PartnerId::new),
            partner_role: None,
            channel: None,
            priority,
            effective_from: Utc::now() - chrono::Duration::days(1),
            price: price.parse().unwrap(),
        }
    }

    #[test]
    fn highest_priority_wins_and_effective_future_is_ignored() {
        let now = Utc::now();
        let mut lower = candidate("LOW", 1, "10", false);
        let higher = candidate("HIGH", 9, "12", false);
        lower.effective_from = now + chrono::Duration::days(1);
        let result =
            PriceResolver::resolve(vec![lower, higher], now, "8".parse().unwrap()).unwrap();
        assert_eq!(result.price, "12".parse::<Decimal>().unwrap());
        assert_eq!(result.price_list_code.as_deref(), Some("HIGH"));
        assert_eq!(result.source, PriceSource::PriceList);
    }

    #[test]
    fn equal_precedence_with_different_prices_is_rejected() {
        let now = Utc::now();
        let mut left = candidate("A", 5, "10", false);
        let right = candidate("B", 5, "11", false);
        left.effective_from = right.effective_from;
        assert!(PriceResolver::resolve(vec![left, right], now, "8".parse().unwrap()).is_err());
    }

    #[test]
    fn no_candidate_uses_input_price() {
        let result = PriceResolver::resolve(vec![], Utc::now(), "8".parse().unwrap()).unwrap();
        assert_eq!(result.price, "8".parse::<Decimal>().unwrap());
        assert_eq!(result.source, PriceSource::Input);
        assert_eq!(result.rule, "input");
    }
}
