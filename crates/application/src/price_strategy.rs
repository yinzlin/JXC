use std::str::FromStr;
use std::sync::Arc;

use jxc_contracts::*;
use jxc_domain::{
    CatalogRepository, DomainError, PartnerRepository, PriceStrategy, PriceStrategyId,
    PriceStrategyKind, PriceStrategyRepository, ProductRepository, TenantId,
};

use crate::{ActorContext, AppError, PriceStrategyWritePort, require_admin};

pub struct PriceStrategyService {
    repo: Arc<dyn PriceStrategyRepository>,
    writer: Arc<dyn PriceStrategyWritePort>,
    products: Arc<dyn ProductRepository>,
    partners: Arc<dyn PartnerRepository>,
    /// 可选：旧商品→SKU 桥接。未注入时跳过（保持向后兼容）。
    catalog: Option<Arc<dyn CatalogRepository>>,
}

impl PriceStrategyService {
    pub fn new(
        repo: Arc<dyn PriceStrategyRepository>,
        writer: Arc<dyn PriceStrategyWritePort>,
        products: Arc<dyn ProductRepository>,
        partners: Arc<dyn PartnerRepository>,
    ) -> Self {
        Self {
            repo,
            writer,
            products,
            partners,
            catalog: None,
        }
    }

    pub fn with_catalog_repository(mut self, catalog: Arc<dyn CatalogRepository>) -> Self {
        self.catalog = Some(catalog);
        self
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        kind: Option<String>,
        product_id: Option<String>,
        sku_id: Option<String>,
        partner_id: Option<String>,
    ) -> Result<Vec<PriceStrategyDto>, AppError> {
        require_admin(actor.role)?;
        let kind_enum = kind
            .map(|k| {
                PriceStrategyKind::from_str(&k)
                    .ok_or_else(|| DomainError::validation("价格策略类型无效"))
            })
            .transpose()?;
        let pid = product_id
            .map(|p| {
                jxc_domain::ProductId::from_str(&p)
                    .map_err(|_| DomainError::validation("商品ID格式无效"))
            })
            .transpose()?;
        let sku_id = sku_id
            .map(|p| {
                jxc_domain::SkuId::from_str(&p)
                    .map_err(|_| DomainError::validation("SKU ID格式无效"))
            })
            .transpose()?;
        let partner = partner_id
            .map(|p| {
                jxc_domain::PartnerId::from_str(&p)
                    .map_err(|_| DomainError::validation("往来单位ID格式无效"))
            })
            .transpose()?;
        let page = self
            .repo
            .list(
                actor.tenant_id,
                kind_enum,
                pid,
                sku_id,
                partner,
                Default::default(),
            )
            .await?;
        let mut result = Vec::new();
        for strategy in page.items {
            result.push(self.to_dto(actor.tenant_id, strategy).await?);
        }
        Ok(result)
    }

    pub async fn create(
        &self,
        actor: ActorContext,
        request: CreatePriceStrategyRequest,
        key: &str,
    ) -> Result<PriceStrategyDto, AppError> {
        require_admin(actor.role)?;
        let kind = PriceStrategyKind::from_str(&request.kind)
            .ok_or_else(|| DomainError::validation("价格策略类型无效"))?;
        let product_id = jxc_domain::ProductId::from_str(&request.product_id)
            .map_err(|_| DomainError::validation("商品ID格式无效"))?;
        // 校验商品存在
        self.products
            .find(actor.tenant_id, product_id)
            .await?
            .ok_or_else(|| DomainError::not_found("商品不存在"))?;
        let partner_id = match &request.partner_id {
            Some(pid) => {
                let id = jxc_domain::PartnerId::from_str(pid)
                    .map_err(|_| DomainError::validation("往来单位ID格式无效"))?;
                self.partners
                    .find(actor.tenant_id, id)
                    .await?
                    .ok_or_else(|| DomainError::not_found("往来单位不存在"))?;
                Some(id)
            }
            None => None,
        };
        let price = request
            .price
            .parse::<rust_decimal::Decimal>()
            .map_err(|_| DomainError::validation("价格格式无效"))?;
        let effective_from =
            chrono::NaiveDateTime::parse_from_str(&request.effective_from, "%Y-%m-%dT%H:%M:%S")
                .or_else(|_| {
                    chrono::NaiveDate::parse_from_str(&request.effective_from, "%Y-%m-%d")
                        .map(|d| d.and_hms_opt(0, 0, 0).unwrap())
                })
                .map_err(|_| DomainError::validation("生效起始日期格式无效，应为 YYYY-MM-DD"))?
                .and_utc();
        let effective_to = match &request.effective_to {
            Some(s) if !s.is_empty() => Some(
                chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
                    .map_err(|_| DomainError::validation("生效结束日期格式无效，应为 YYYY-MM-DD"))?
                    .and_hms_opt(23, 59, 59)
                    .unwrap()
                    .and_utc(),
            ),
            _ => None,
        };
        let partner_role = match &request.partner_role {
            Some(r) if !r.is_empty() => Some(match r.as_str() {
                "customer" => jxc_domain::PartnerRole::Customer,
                "supplier" => jxc_domain::PartnerRole::Supplier,
                _ => return Err(DomainError::validation("往来单位角色无效").into()),
            }),
            // 未指定具体往来单位时，按 kind 推导默认角色（"全部"模式：该商品针对该角色下所有往来单位生效）
            None if partner_id.is_none() => Some(match kind {
                PriceStrategyKind::Purchase => jxc_domain::PartnerRole::Supplier,
                PriceStrategyKind::Sales => jxc_domain::PartnerRole::Customer,
            }),
            _ => None,
        };
        let mut strategy = PriceStrategy::new(
            actor.tenant_id,
            kind,
            product_id,
            partner_id,
            partner_role,
            price,
            effective_from,
            effective_to,
            request.remark.clone(),
        )?;
        // 旧商品已绑定 SKU 时自动回填 sku_id（旧→新桥接）
        if let Some(catalog) = &self.catalog {
            if let Some(binding) = catalog
                .product_sku_binding(actor.tenant_id, product_id)
                .await?
            {
                strategy.sku_id = Some(binding.sku_id);
            }
        }
        let saved = self
            .writer
            .create_strategy(&strategy, actor.user_id, key)
            .await?;
        Ok(self.to_dto(actor.tenant_id, saved).await?)
    }

    pub async fn update(
        &self,
        actor: ActorContext,
        id: String,
        request: UpdatePriceStrategyRequest,
        key: &str,
    ) -> Result<PriceStrategyDto, AppError> {
        require_admin(actor.role)?;
        let strategy_id = PriceStrategyId::from_str(&id)
            .map_err(|_| DomainError::validation("价格策略ID格式无效"))?;
        let mut strategy = self
            .repo
            .find(actor.tenant_id, strategy_id)
            .await?
            .ok_or_else(|| DomainError::not_found("价格策略不存在"))?;
        let price = request
            .price
            .parse::<rust_decimal::Decimal>()
            .map_err(|_| DomainError::validation("价格格式无效"))?;
        let effective_from = chrono::NaiveDate::parse_from_str(&request.effective_from, "%Y-%m-%d")
            .map_err(|_| DomainError::validation("生效起始日期格式无效，应为 YYYY-MM-DD"))?
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc();
        let effective_to = match &request.effective_to {
            Some(s) if !s.is_empty() => Some(
                chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
                    .map_err(|_| DomainError::validation("生效结束日期格式无效，应为 YYYY-MM-DD"))?
                    .and_hms_opt(23, 59, 59)
                    .unwrap()
                    .and_utc(),
            ),
            _ => None,
        };
        strategy.update(
            price,
            effective_from,
            effective_to,
            request.remark.clone(),
            request.active,
        )?;
        let saved = self
            .writer
            .update_strategy(&strategy, actor.user_id, key)
            .await?;
        Ok(self.to_dto(actor.tenant_id, saved).await?)
    }

    pub async fn delete(&self, actor: ActorContext, id: String, key: &str) -> Result<(), AppError> {
        require_admin(actor.role)?;
        let strategy_id = PriceStrategyId::from_str(&id)
            .map_err(|_| DomainError::validation("价格策略ID格式无效"))?;
        // 确认存在
        self.repo
            .find(actor.tenant_id, strategy_id)
            .await?
            .ok_or_else(|| DomainError::not_found("价格策略不存在"))?;
        self.writer
            .delete_strategy(actor.tenant_id, strategy_id, actor.user_id, key)
            .await?;
        Ok(())
    }

    async fn to_dto(
        &self,
        tenant_id: TenantId,
        strategy: PriceStrategy,
    ) -> Result<PriceStrategyDto, AppError> {
        let product = self.products.find(tenant_id, strategy.product_id).await?;
        let product_name = product.as_ref().map(|p| p.name.clone());
        let product_sku = product.as_ref().map(|p| p.sku.clone());
        let partner_name = match strategy.partner_id {
            Some(pid) => self.partners.find(tenant_id, pid).await?.map(|p| p.name),
            None => None,
        };
        Ok(PriceStrategyDto {
            id: strategy.id.to_string(),
            kind: strategy.kind.as_str().to_string(),
            product_id: strategy.product_id.to_string(),
            sku_id: strategy.sku_id.map(|id| id.to_string()),
            product_name,
            product_sku,
            partner_id: strategy.partner_id.map(|p| p.to_string()),
            partner_name,
            partner_role: strategy.partner_role.map(|r| r.as_str().to_string()),
            price: strategy.price.to_string(),
            effective_from: strategy.effective_from.format("%Y-%m-%d").to_string(),
            effective_to: strategy
                .effective_to
                .map(|d| d.format("%Y-%m-%d").to_string()),
            remark: strategy.remark,
            active: strategy.active,
            created_at: strategy.created_at.format("%Y-%m-%d %H:%M").to_string(),
        })
    }
}
