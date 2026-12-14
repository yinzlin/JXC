use std::sync::Arc;

use jxc_contracts::{
    MasterDataAuditFieldChangeDto, MasterDataAuditLogDto, MasterDataAuditQuery, Page,
};
use jxc_domain::{GoodsRepository, MasterDataAuditTargetType, UserId};

use crate::{ActorContext, AppError, pagination, require_admin};

pub struct MasterDataAuditService {
    goods: Arc<dyn GoodsRepository>,
}

impl MasterDataAuditService {
    pub fn new(goods: Arc<dyn GoodsRepository>) -> Self {
        Self { goods }
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        query: MasterDataAuditQuery,
    ) -> Result<Page<MasterDataAuditLogDto>, AppError> {
        require_admin(actor.role)?;
        let target_type = query
            .target_type
            .as_deref()
            .map(|value| {
                MasterDataAuditTargetType::parse(value).ok_or_else(|| {
                    AppError::validation(
                        "target_type 必须是 goods、sku、product、product_barcode、product_alias、product_partner_link、price_strategy 或 product_scale_code",
                    )
                })
            })
            .transpose()?;
        let operator_user_id = query.operator_user_id.map(UserId::from);
        let pagination = pagination(query.limit, query.offset)?;
        let (logs, total) = self
            .goods
            .list_master_data_audit_logs(
                actor.tenant_id,
                target_type,
                query.target_id,
                operator_user_id,
                pagination.limit,
                pagination.offset,
            )
            .await?;
        let mut items = Vec::with_capacity(logs.len());
        for log in logs {
            let (target_code, target_name) = match log.target_type {
                MasterDataAuditTargetType::Goods => self
                    .goods
                    .find_goods(actor.tenant_id, log.target_id.into())
                    .await?
                    .map(|item| (Some(item.goods_code), Some(item.name)))
                    .unwrap_or((None, None)),
                MasterDataAuditTargetType::Sku => self
                    .goods
                    .find_sku(actor.tenant_id, log.target_id.into())
                    .await?
                    .map(|item| (Some(item.sku_code), Some(item.unit_name)))
                    .unwrap_or((None, None)),
                _ => (None, None),
            };
            items.push(MasterDataAuditLogDto {
                id: log.id,
                operator_user_id: log.operator_user_id.map(|id| id.as_uuid()),
                operator_name: log.operator_name,
                operate_type: log.operate_type.as_str().to_string(),
                target_type: log.target_type.as_str().to_string(),
                target_id: log.target_id,
                target_code,
                target_name,
                changes: log
                    .diff
                    .into_iter()
                    .map(|change| MasterDataAuditFieldChangeDto {
                        field: change.field,
                        before: change.before,
                        after: change.after,
                    })
                    .collect(),
                created_at: log.created_at,
            });
        }
        Ok(Page {
            items,
            total,
            limit: pagination.limit,
            offset: pagination.offset,
        })
    }
}
