use std::{str::FromStr, sync::Arc};

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use jxc_contracts::{
    AttributeDefinitionDto, CreateAttributeDefinitionRequest, GoodsAttributeValueDto,
    Page as ContractPage, SetGoodsAttributeValueRequest, UpdateAttributeDefinitionRequest,
};
use jxc_domain::*;

use crate::{ActorContext, AppError, require_admin};

pub struct AttributeService {
    repo: Arc<dyn AttributeRepository>,
    goods: Arc<dyn GoodsRepository>,
}

impl AttributeService {
    pub fn new(repo: Arc<dyn AttributeRepository>, goods: Arc<dyn GoodsRepository>) -> Self {
        Self { repo, goods }
    }

    pub async fn list_definitions(
        &self,
        actor: ActorContext,
        status: Option<&str>,
        industry_code: Option<&str>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<ContractPage<AttributeDefinitionDto>, AppError> {
        let status = match status.filter(|value| !value.trim().is_empty()) {
            Some(value) => Some(
                AttributeDefinitionStatus::parse(value)
                    .ok_or_else(|| AppError::validation("属性定义状态无效"))?,
            ),
            None => None,
        };
        let limit = limit.unwrap_or(50).clamp(1, 200);
        let offset = offset.unwrap_or(0).max(0);
        let page = self
            .repo
            .list_definitions(
                actor.tenant_id,
                status,
                industry_code.filter(|value| !value.trim().is_empty()),
                limit,
                offset,
            )
            .await?;
        Ok(ContractPage::new(
            page.items.iter().map(to_definition_dto).collect(),
            page.total,
            limit,
            offset,
        ))
    }

    pub async fn get_definition(
        &self,
        actor: ActorContext,
        id: &str,
    ) -> Result<AttributeDefinitionDto, AppError> {
        Ok(to_definition_dto(
            &self.load_definition(actor.tenant_id, id).await?,
        ))
    }

    pub async fn create_definition(
        &self,
        actor: ActorContext,
        request: CreateAttributeDefinitionRequest,
    ) -> Result<AttributeDefinitionDto, AppError> {
        require_admin(actor.role)?;
        let value_type = AttributeValueType::parse(&request.value_type)
            .ok_or_else(|| AppError::validation("属性类型无效"))?;
        let definition = AttributeDefinition::new(
            actor.tenant_id,
            request.code,
            request.name,
            value_type,
            request.version,
            parse_date(&request.effective_from, false)?,
            parse_optional_date(request.effective_to.as_deref())?,
            request.max_length,
            request.options,
            request.industry_code,
            request.remark,
        )?;
        self.ensure_version_available(&definition, None).await?;
        self.repo.create_definition(&definition).await?;
        Ok(to_definition_dto(&definition))
    }

    pub async fn update_definition(
        &self,
        actor: ActorContext,
        id: &str,
        request: UpdateAttributeDefinitionRequest,
    ) -> Result<AttributeDefinitionDto, AppError> {
        require_admin(actor.role)?;
        let mut definition = self.load_definition(actor.tenant_id, id).await?;
        let status = AttributeDefinitionStatus::parse(&request.status)
            .ok_or_else(|| AppError::validation("属性定义状态无效"))?;
        definition.update(
            request.name,
            request.version,
            status,
            parse_date(&request.effective_from, false)?,
            parse_optional_date(request.effective_to.as_deref())?,
            request.max_length,
            request.options,
            request.industry_code,
            request.remark,
        )?;
        self.ensure_version_available(&definition, Some(definition.id))
            .await?;
        if definition.status == AttributeDefinitionStatus::Active {
            self.repo
                .deactivate_other_versions(actor.tenant_id, &definition.code, definition.id)
                .await?;
        }
        self.repo.update_definition(&definition).await?;
        Ok(to_definition_dto(&definition))
    }

    pub async fn set_value(
        &self,
        actor: ActorContext,
        request: SetGoodsAttributeValueRequest,
    ) -> Result<GoodsAttributeValueDto, AppError> {
        require_admin(actor.role)?;
        let goods_id: GoodsId = parse_uuid(&request.goods_id, "商品 ID")?.into();
        self.goods
            .find_goods(actor.tenant_id, goods_id)
            .await?
            .ok_or_else(|| AppError::not_found("商品不存在"))?;
        let definition_id = parse_uuid(&request.definition_id, "属性定义 ID")?;
        let definition = self
            .repo
            .find_definition(actor.tenant_id, definition_id.into())
            .await?
            .ok_or_else(|| AppError::not_found("属性定义不存在"))?;
        let value = GoodsAttributeValue::new(
            actor.tenant_id,
            goods_id,
            &definition,
            &request.value,
            Utc::now(),
        )?;
        self.repo.upsert_value(&value).await?;
        Ok(to_value_dto(&definition, &value))
    }

    pub async fn list_values(
        &self,
        actor: ActorContext,
        goods_id: &str,
    ) -> Result<Vec<GoodsAttributeValueDto>, AppError> {
        let goods_id: GoodsId = parse_uuid(goods_id, "商品 ID")?.into();
        Ok(self
            .repo
            .list_values(actor.tenant_id, goods_id)
            .await?
            .iter()
            .map(|(definition, value)| to_value_dto(definition, value))
            .collect())
    }

    async fn load_definition(
        &self,
        tenant_id: TenantId,
        id: &str,
    ) -> Result<AttributeDefinition, AppError> {
        let id = parse_uuid(id, "属性定义 ID")?;
        self.repo
            .find_definition(tenant_id, id.into())
            .await?
            .ok_or_else(|| AppError::not_found("属性定义不存在"))
    }

    async fn ensure_version_available(
        &self,
        definition: &AttributeDefinition,
        except: Option<AttributeDefinitionId>,
    ) -> Result<(), AppError> {
        if let Some(existing) = self
            .repo
            .find_definition_by_code(definition.tenant_id, &definition.code, &definition.version)
            .await?
            && except.is_none_or(|id| existing.id != id)
        {
            return Err(AppError::conflict("属性定义版本已存在"));
        }
        Ok(())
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

fn to_definition_dto(definition: &AttributeDefinition) -> AttributeDefinitionDto {
    AttributeDefinitionDto {
        id: definition.id.to_string(),
        code: definition.code.clone(),
        name: definition.name.clone(),
        value_type: definition.value_type.as_str().into(),
        version: definition.version.clone(),
        status: definition.status.as_str().into(),
        effective_from: definition.effective_from.to_rfc3339(),
        effective_to: definition.effective_to.map(|value| value.to_rfc3339()),
        max_length: definition.max_length,
        options: definition.options.clone(),
        industry_code: definition.industry_code.clone(),
        remark: definition.remark.clone(),
        created_at: definition.created_at.to_rfc3339(),
    }
}

fn to_value_dto(
    definition: &AttributeDefinition,
    value: &GoodsAttributeValue,
) -> GoodsAttributeValueDto {
    GoodsAttributeValueDto {
        id: value.id.to_string(),
        goods_id: value.goods_id.to_string(),
        definition_id: value.definition_id.to_string(),
        definition_code: definition.code.clone(),
        definition_name: definition.name.clone(),
        value_type: definition.value_type.as_str().into(),
        value: value.value.clone(),
        updated_at: value.updated_at.to_rfc3339(),
    }
}
