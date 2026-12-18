use std::{str::FromStr, sync::Arc};

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use jxc_contracts::{
    AddBomItemRequest, BomDto, BomItemDto, CreateBomRequest, Page as ContractPage, UpdateBomRequest,
};
use jxc_domain::*;

use crate::{ActorContext, AppError, require_admin};

pub struct BomService {
    repo: Arc<dyn BomRepository>,
    goods: Arc<dyn GoodsRepository>,
}

impl BomService {
    pub fn new(repo: Arc<dyn BomRepository>, goods: Arc<dyn GoodsRepository>) -> Self {
        Self { repo, goods }
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        goods_id: Option<&str>,
        enabled: Option<bool>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<ContractPage<BomDto>, AppError> {
        let goods_id = match goods_id.filter(|value| !value.trim().is_empty()) {
            Some(value) => Some(parse_uuid(value, "商品 ID")?.into()),
            None => None,
        };
        let limit = limit.unwrap_or(50).clamp(1, 200);
        let offset = offset.unwrap_or(0).max(0);
        let page = self
            .repo
            .list(actor.tenant_id, goods_id, enabled, limit, offset)
            .await?;
        Ok(ContractPage::new(
            page.items.iter().map(to_dto).collect(),
            page.total,
            limit,
            offset,
        ))
    }

    pub async fn get(&self, actor: ActorContext, id: &str) -> Result<BomDto, AppError> {
        Ok(to_dto(&self.load(actor.tenant_id, id).await?))
    }

    pub async fn create(
        &self,
        actor: ActorContext,
        request: CreateBomRequest,
    ) -> Result<BomDto, AppError> {
        require_admin(actor.role)?;
        let goods_id = parse_goods_id(self, actor.tenant_id, &request.goods_id).await?;
        let bom = Bom::new(
            actor.tenant_id,
            goods_id,
            request.version,
            request.is_default,
            parse_date(&request.effective_from, false)?,
            parse_optional_date(request.effective_to.as_deref())?,
            request.remark,
        )?;
        self.ensure_version_available(&bom, None).await?;
        if bom.is_default {
            self.repo
                .clear_default(actor.tenant_id, goods_id, None)
                .await?;
        }
        self.repo.create(&bom).await?;
        Ok(to_dto(&bom))
    }

    pub async fn update(
        &self,
        actor: ActorContext,
        id: &str,
        request: UpdateBomRequest,
    ) -> Result<BomDto, AppError> {
        require_admin(actor.role)?;
        let mut bom = self.load(actor.tenant_id, id).await?;
        let effective_from = parse_date(&request.effective_from, false)?;
        let effective_to = parse_optional_date(request.effective_to.as_deref())?;
        bom.update(
            request.version,
            request.is_default,
            request.is_enabled,
            effective_from,
            effective_to,
            request.remark,
        )?;
        self.ensure_version_available(&bom, Some(bom.id)).await?;
        if bom.is_default {
            self.repo
                .clear_default(actor.tenant_id, bom.goods_id, Some(bom.id))
                .await?;
        }
        self.repo.update(&bom).await?;
        Ok(to_dto(&bom))
    }

    pub async fn delete(&self, actor: ActorContext, id: &str) -> Result<(), AppError> {
        require_admin(actor.role)?;
        let bom = self.load(actor.tenant_id, id).await?;
        if bom.is_default {
            let page = self
                .repo
                .list(actor.tenant_id, Some(bom.goods_id), None, 200, 0)
                .await?;
            if page.total > 1 {
                return Err(AppError::conflict(
                    "默认 BOM 版本不能直接删除，请先切换默认版本",
                ));
            }
        }
        self.repo.delete(actor.tenant_id, bom.id).await?;
        Ok(())
    }

    pub async fn list_items(
        &self,
        actor: ActorContext,
        id: &str,
    ) -> Result<Vec<BomItemDto>, AppError> {
        let bom = self.load(actor.tenant_id, id).await?;
        Ok(self
            .repo
            .list_items(actor.tenant_id, bom.id)
            .await?
            .iter()
            .map(to_item_dto)
            .collect())
    }

    pub async fn add_item(
        &self,
        actor: ActorContext,
        id: &str,
        request: AddBomItemRequest,
    ) -> Result<BomItemDto, AppError> {
        require_admin(actor.role)?;
        let bom = self.load(actor.tenant_id, id).await?;
        let material_goods_id =
            parse_goods_id(self, actor.tenant_id, &request.material_goods_id).await?;
        if material_goods_id == bom.goods_id {
            return Err(AppError::validation("BOM 子件不能引用父件自身"));
        }
        let exists = self
            .repo
            .list_items(actor.tenant_id, bom.id)
            .await?
            .into_iter()
            .any(|item| item.material_goods_id == material_goods_id);
        if exists {
            return Err(AppError::conflict("BOM 子件已存在"));
        }
        let item = BomItem::new(actor.tenant_id, bom.id, material_goods_id, request.quantity)?;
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
        let bom = self.load(actor.tenant_id, id).await?;
        let item_id = parse_uuid(item_id, "BOM 明细 ID")?;
        let item = self
            .repo
            .list_items(actor.tenant_id, bom.id)
            .await?
            .into_iter()
            .find(|item| item.id.as_uuid() == item_id)
            .ok_or_else(|| AppError::not_found("BOM 明细不存在"))?;
        self.repo.delete_item(actor.tenant_id, item.id).await?;
        Ok(())
    }

    async fn load(&self, tenant_id: TenantId, id: &str) -> Result<Bom, AppError> {
        let id = parse_uuid(id, "BOM ID")?;
        self.repo
            .find(tenant_id, id.into())
            .await?
            .ok_or_else(|| AppError::not_found("BOM 不存在"))
    }

    async fn ensure_version_available(
        &self,
        bom: &Bom,
        except: Option<BomId>,
    ) -> Result<(), AppError> {
        if let Some(existing) = self
            .repo
            .find_version(bom.tenant_id, bom.goods_id, &bom.version)
            .await?
            && except.is_none_or(|id| existing.id != id)
        {
            return Err(AppError::conflict("BOM 版本已存在"));
        }
        Ok(())
    }
}

async fn parse_goods_id(
    service: &BomService,
    tenant_id: TenantId,
    value: &str,
) -> Result<GoodsId, AppError> {
    let id: GoodsId = parse_uuid(value, "商品 ID")?.into();
    service
        .goods
        .find_goods(tenant_id, id)
        .await?
        .ok_or_else(|| AppError::not_found("商品不存在"))?;
    Ok(id)
}

fn parse_uuid(value: &str, label: &str) -> Result<uuid::Uuid, AppError> {
    uuid::Uuid::from_str(value)
        .map_err(|_| AppError::from(DomainError::validation(format!("{label}格式无效"))))
}

fn parse_date(value: &str, end_of_day: bool) -> Result<DateTime<Utc>, AppError> {
    if let Ok(value) = DateTime::parse_from_rfc3339(value) {
        return Ok(value.with_timezone(&Utc));
    }
    if let Ok(value) = NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S") {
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

fn parse_optional_date(value: Option<&str>) -> Result<Option<DateTime<Utc>>, AppError> {
    value
        .filter(|value| !value.trim().is_empty())
        .map(|value| parse_date(value, true))
        .transpose()
}

fn to_dto(bom: &Bom) -> BomDto {
    BomDto {
        id: bom.id.to_string(),
        goods_id: bom.goods_id.to_string(),
        version: bom.version.clone(),
        is_default: bom.is_default,
        is_enabled: bom.is_enabled,
        status: BomStatus::of(bom).as_str().into(),
        effective_from: bom.effective_from.to_rfc3339(),
        effective_to: bom.effective_to.map(|value| value.to_rfc3339()),
        remark: bom.remark.clone(),
        created_at: bom.created_at.to_rfc3339(),
    }
}

fn to_item_dto(item: &BomItem) -> BomItemDto {
    BomItemDto {
        id: item.id.to_string(),
        bom_id: item.bom_id.to_string(),
        material_goods_id: item.material_goods_id.to_string(),
        quantity: item.quantity,
    }
}
