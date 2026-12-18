use std::{str::FromStr, sync::Arc};

use chrono::{DateTime, NaiveDate, Utc};
use jxc_contracts::{
    AddPriceListItemRequest, CreatePriceListRequest, Page as ContractPage, PriceListDto,
    PriceListItemDto, PriceSnapshotDto, ResolvePriceRequest, ResolvePriceResponse,
    UpdatePriceListRequest,
};
use jxc_domain::*;
use rust_decimal::Decimal;

use crate::{ActorContext, AppError, require_admin};

pub struct PriceListService {
    repo: Arc<dyn PriceListRepository>,
    skus: Arc<dyn GoodsRepository>,
    partners: Arc<dyn PartnerRepository>,
}

impl PriceListService {
    pub fn new(
        repo: Arc<dyn PriceListRepository>,
        skus: Arc<dyn GoodsRepository>,
        partners: Arc<dyn PartnerRepository>,
    ) -> Self {
        Self {
            repo,
            skus,
            partners,
        }
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        kind: Option<String>,
        active: Option<bool>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<ContractPage<PriceListDto>, AppError> {
        let kind = kind.map(|value| parse_kind(&value)).transpose()?;
        let limit = limit.unwrap_or(50).clamp(1, 200);
        let offset = offset.unwrap_or(0).max(0);
        let page = self
            .repo
            .list_lists(actor.tenant_id, kind, active, limit, offset)
            .await?;
        Ok(ContractPage::new(
            page.items.iter().map(to_list_dto).collect(),
            page.total,
            limit,
            offset,
        ))
    }

    pub async fn get(&self, actor: ActorContext, id: &str) -> Result<PriceListDto, AppError> {
        Ok(to_list_dto(&self.load(actor.tenant_id, id).await?))
    }

    pub async fn create(
        &self,
        actor: ActorContext,
        request: CreatePriceListRequest,
    ) -> Result<PriceListDto, AppError> {
        require_admin(actor.role)?;
        let kind = parse_kind(&request.kind)?;
        let partner_id = self
            .parse_partner(actor.tenant_id, request.partner_id.as_deref())
            .await?;
        let partner_role = parse_role(request.partner_role.as_deref())?;
        let effective_from = parse_date(&request.effective_from, false)?;
        let effective_to = request
            .effective_to
            .as_deref()
            .filter(|value| !value.is_empty())
            .map(|value| parse_date(value, true))
            .transpose()?;
        if self
            .repo
            .find_list_by_code(actor.tenant_id, &request.code)
            .await?
            .is_some()
        {
            return Err(AppError::conflict("价格表编码已存在"));
        }
        let mut list = PriceList::new(
            actor.tenant_id,
            request.code,
            request.name,
            kind,
            partner_id,
            partner_role,
            request.channel,
            request.priority,
            effective_from,
            effective_to,
            request.remark,
        )?;
        if let Some(role) = list.partner_role {
            if let Some(partner) = partner_id
                && !self
                    .partners
                    .find(actor.tenant_id, partner)
                    .await?
                    .map(|value| value.roles.contains(&role))
                    .unwrap_or(false)
            {
                return Err(AppError::validation("往来单位不具备该价格表角色"));
            }
            list.partner_role = Some(role);
        }
        self.repo.create_list(&list).await?;
        Ok(to_list_dto(&list))
    }

    pub async fn update(
        &self,
        actor: ActorContext,
        id: &str,
        request: UpdatePriceListRequest,
    ) -> Result<PriceListDto, AppError> {
        require_admin(actor.role)?;
        let mut list = self.load(actor.tenant_id, id).await?;
        let partner_id = self
            .parse_partner(actor.tenant_id, request.partner_id.as_deref())
            .await?;
        let partner_role = parse_role(request.partner_role.as_deref())?;
        list.update(
            request.name,
            partner_id,
            partner_role,
            request.channel,
            request.priority,
            parse_date(&request.effective_from, false)?,
            request
                .effective_to
                .as_deref()
                .filter(|value| !value.is_empty())
                .map(|value| parse_date(value, true))
                .transpose()?,
            request.remark,
            request.active,
        )?;
        self.repo.update_list(&list).await?;
        Ok(to_list_dto(&list))
    }

    pub async fn delete(&self, actor: ActorContext, id: &str) -> Result<(), AppError> {
        require_admin(actor.role)?;
        let list = self.load(actor.tenant_id, id).await?;
        self.repo.delete_list(actor.tenant_id, list.id).await?;
        Ok(())
    }

    pub async fn list_items(
        &self,
        actor: ActorContext,
        id: &str,
    ) -> Result<Vec<PriceListItemDto>, AppError> {
        let list = self.load(actor.tenant_id, id).await?;
        Ok(self
            .repo
            .list_items(actor.tenant_id, list.id)
            .await?
            .iter()
            .map(to_item_dto)
            .collect())
    }

    pub async fn add_item(
        &self,
        actor: ActorContext,
        id: &str,
        request: AddPriceListItemRequest,
    ) -> Result<PriceListItemDto, AppError> {
        require_admin(actor.role)?;
        let list = self.load(actor.tenant_id, id).await?;
        let sku_id = parse_uuid(&request.sku_id, "SKU ID")?;
        self.skus
            .find_sku(actor.tenant_id, sku_id.into())
            .await?
            .ok_or_else(|| AppError::not_found("SKU 不存在"))?;
        let item = PriceListItem::new(actor.tenant_id, list.id, sku_id.into(), request.price)?;
        self.repo.add_item(&item).await?;
        Ok(to_item_dto(&item))
    }

    pub async fn delete_item(
        &self,
        actor: ActorContext,
        id: &str,
        item_id: &str,
    ) -> Result<(), AppError> {
        require_admin(actor.role)?;
        let list = self.load(actor.tenant_id, id).await?;
        let item_id = parse_uuid(item_id, "价格明细 ID")?;
        let item = self
            .repo
            .list_items(actor.tenant_id, list.id)
            .await?
            .into_iter()
            .find(|item| item.id.as_uuid() == item_id)
            .ok_or_else(|| AppError::not_found("价格明细不存在"))?;
        self.repo.delete_item(actor.tenant_id, item.id).await?;
        Ok(())
    }

    pub async fn resolve(
        &self,
        actor: ActorContext,
        request: ResolvePriceRequest,
    ) -> Result<ResolvePriceResponse, AppError> {
        let kind = parse_kind(&request.kind)?;
        let sku_id = parse_uuid(&request.sku_id, "SKU ID")?;
        let partner_id = parse_uuid(&request.partner_id, "往来单位 ID")?;
        let partner_role = parse_role(Some(&request.partner_role))?
            .ok_or_else(|| AppError::validation("往来单位角色无效"))?;
        let at = match request.at.as_deref() {
            Some(value) if !value.is_empty() => parse_datetime(value)?,
            _ => Utc::now(),
        };
        let resolution = self
            .resolve_for_order(
                actor.tenant_id,
                kind,
                sku_id.into(),
                partner_id.into(),
                partner_role,
                request.channel,
                at,
                request.requested_price,
            )
            .await?;
        Ok(to_resolve_dto(&resolution))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn resolve_for_order(
        &self,
        tenant_id: TenantId,
        kind: PriceListKind,
        sku_id: SkuId,
        partner_id: PartnerId,
        partner_role: PartnerRole,
        channel: Option<String>,
        at: DateTime<Utc>,
        requested_price: Decimal,
    ) -> Result<PriceResolution, AppError> {
        let candidates = self
            .repo
            .resolve_candidates(&PriceListQuery {
                tenant_id,
                kind,
                sku_id,
                partner_id,
                partner_role,
                channel,
                at,
            })
            .await?;
        Ok(PriceResolver::resolve(candidates, at, requested_price)?)
    }

    pub async fn save_snapshot(
        &self,
        tenant_id: TenantId,
        order_type: PriceListKind,
        order_id: uuid::Uuid,
        line_id: uuid::Uuid,
        resolution: &PriceResolution,
        at: DateTime<Utc>,
    ) -> Result<(), AppError> {
        let snapshot = OrderPriceSnapshot {
            id: OrderPriceSnapshotId::new(),
            tenant_id,
            order_type,
            order_id,
            line_id,
            source: resolution.source,
            price_list_id: resolution.price_list_id,
            price_list_code: resolution.price_list_code.clone(),
            price_list_name: resolution.price_list_name.clone(),
            rule: Some(resolution.rule.clone()),
            resolved_price: resolution.price,
            resolved_at: at,
        };
        self.repo.save_order_price_snapshot(&snapshot).await?;
        Ok(())
    }

    pub async fn snapshots(
        &self,
        tenant_id: TenantId,
        order_type: PriceListKind,
        order_id: uuid::Uuid,
    ) -> Result<Vec<PriceSnapshotDto>, AppError> {
        Ok(self
            .repo
            .order_price_snapshots(tenant_id, order_type, order_id)
            .await?
            .iter()
            .map(to_snapshot_dto)
            .collect())
    }

    async fn parse_partner(
        &self,
        tenant_id: TenantId,
        value: Option<&str>,
    ) -> Result<Option<PartnerId>, AppError> {
        let Some(value) = value.filter(|value| !value.trim().is_empty()) else {
            return Ok(None);
        };
        let id: PartnerId = parse_uuid(value, "往来单位 ID")?.into();
        self.partners
            .find(tenant_id, id)
            .await?
            .ok_or_else(|| AppError::not_found("往来单位不存在"))?;
        Ok(Some(id))
    }

    async fn load(&self, tenant_id: TenantId, id: &str) -> Result<PriceList, AppError> {
        let id = parse_uuid(id, "价格表 ID")?;
        self.repo
            .find_list(tenant_id, id.into())
            .await?
            .ok_or_else(|| AppError::not_found("价格表不存在"))
    }
}

fn parse_kind(value: &str) -> Result<PriceListKind, AppError> {
    PriceListKind::parse_code(value)
        .ok_or_else(|| AppError::from(DomainError::validation("价格表类型无效")))
}

fn parse_role(value: Option<&str>) -> Result<Option<PartnerRole>, AppError> {
    match value.filter(|value| !value.trim().is_empty()) {
        Some("supplier") => Ok(Some(PartnerRole::Supplier)),
        Some("customer") => Ok(Some(PartnerRole::Customer)),
        Some(_) => Err(AppError::from(DomainError::validation("往来单位角色无效"))),
        None => Ok(None),
    }
}

fn parse_uuid(value: &str, label: &str) -> Result<uuid::Uuid, AppError> {
    uuid::Uuid::from_str(value)
        .map_err(|_| AppError::from(DomainError::validation(format!("{label}格式无效"))))
}

fn parse_date(value: &str, end_of_day: bool) -> Result<DateTime<Utc>, AppError> {
    if let Ok(value) = DateTime::parse_from_rfc3339(value) {
        return Ok(value.with_timezone(&Utc));
    }
    if let Ok(value) = chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S") {
        return Ok(value.and_utc());
    }
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map_err(|_| AppError::from(DomainError::validation("日期格式无效，应为 YYYY-MM-DD")))?;
    let time = if end_of_day {
        date.and_hms_opt(23, 59, 59)
    } else {
        date.and_hms_opt(0, 0, 0)
    }
    .expect("有效日期时间");
    Ok(time.and_utc())
}

fn parse_datetime(value: &str) -> Result<DateTime<Utc>, AppError> {
    parse_date(value, false)
}

fn to_list_dto(list: &PriceList) -> PriceListDto {
    PriceListDto {
        id: list.id.to_string(),
        code: list.code.clone(),
        name: list.name.clone(),
        kind: list.kind.as_str().into(),
        partner_id: list.partner_id.map(|id| id.to_string()),
        partner_role: list.partner_role.map(|role| role.as_str().into()),
        channel: list.channel.clone(),
        priority: list.priority,
        effective_from: list.effective_from.to_rfc3339(),
        effective_to: list.effective_to.map(|value| value.to_rfc3339()),
        active: list.active,
        remark: list.remark.clone(),
        created_at: list.created_at.to_rfc3339(),
    }
}

fn to_item_dto(item: &PriceListItem) -> PriceListItemDto {
    PriceListItemDto {
        id: item.id.to_string(),
        price_list_id: item.price_list_id.to_string(),
        sku_id: item.sku_id.to_string(),
        price: item.price,
    }
}

pub fn to_resolve_dto(resolution: &PriceResolution) -> ResolvePriceResponse {
    ResolvePriceResponse {
        price: resolution.price,
        source: resolution.source.as_str().into(),
        price_list_id: resolution.price_list_id.map(|id| id.to_string()),
        price_list_code: resolution.price_list_code.clone(),
        price_list_name: resolution.price_list_name.clone(),
        priority: resolution.priority,
        rule: resolution.rule.clone(),
    }
}

fn to_snapshot_dto(snapshot: &OrderPriceSnapshot) -> PriceSnapshotDto {
    PriceSnapshotDto {
        id: snapshot.id.to_string(),
        order_type: snapshot.order_type.as_str().into(),
        order_id: snapshot.order_id.to_string(),
        line_id: snapshot.line_id.to_string(),
        price_source: snapshot.source.as_str().into(),
        price_list_id: snapshot.price_list_id.map(|id| id.to_string()),
        price_list_code: snapshot.price_list_code.clone(),
        price_list_name: snapshot.price_list_name.clone(),
        rule: snapshot.rule.clone(),
        resolved_price: snapshot.resolved_price,
        resolved_at: snapshot.resolved_at.to_rfc3339(),
    }
}
