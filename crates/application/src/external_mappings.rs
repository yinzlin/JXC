use std::sync::Arc;

use jxc_contracts::{BindExternalMappingRequest, ExternalMappingDto, Page as ContractPage};
use jxc_domain::*;
use rust_decimal::{Decimal, prelude::ToPrimitive};

use crate::{ActorContext, AppError, require_admin};

pub struct ExternalMappingService {
    repository: Arc<dyn ExternalMappingRepository>,
}

impl ExternalMappingService {
    pub fn new(repository: Arc<dyn ExternalMappingRepository>) -> Self {
        Self { repository }
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        entity_type: Option<String>,
        source_system: Option<String>,
        target_id: Option<uuid::Uuid>,
        limit: i64,
        offset: i64,
    ) -> Result<ContractPage<ExternalMappingDto>, AppError> {
        let entity_type = entity_type
            .as_deref()
            .map(ExternalEntityType::parse)
            .transpose()?;
        let source_system = source_system
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        if source_system
            .as_ref()
            .is_some_and(|value| value.chars().count() > 64)
        {
            return Err(AppError::validation("来源系统长度不能超过 64 个字符"));
        }
        let limit = limit.clamp(1, 200);
        let offset = offset.max(0);
        let page = self
            .repository
            .list(
                actor.tenant_id,
                ExternalMappingFilter {
                    entity_type,
                    source_system,
                    target_id,
                    limit,
                    offset,
                },
            )
            .await?;
        Ok(ContractPage::new(
            page.items.into_iter().map(mapping_dto).collect(),
            page.total,
            limit,
            offset,
        ))
    }

    pub async fn get(
        &self,
        actor: ActorContext,
        id: ExternalMappingId,
    ) -> Result<ExternalMappingDto, AppError> {
        self.repository
            .get(actor.tenant_id, id)
            .await?
            .map(mapping_dto)
            .ok_or_else(|| AppError::not_found("外部编码映射不存在"))
    }

    pub async fn find_by_source(
        &self,
        actor: ActorContext,
        entity_type: String,
        source_system: String,
        source_code: String,
    ) -> Result<ExternalMappingDto, AppError> {
        let entity_type = ExternalEntityType::parse(&entity_type)?;
        let (source_system, source_code) =
            ExternalMapping::normalize_source(source_system, source_code)?;
        self.repository
            .find_by_source(actor.tenant_id, entity_type, &source_system, &source_code)
            .await?
            .map(mapping_dto)
            .ok_or_else(|| AppError::not_found("外部编码映射不存在"))
    }

    pub async fn bind(
        &self,
        actor: ActorContext,
        request: BindExternalMappingRequest,
        idempotency_key: &str,
    ) -> Result<ExternalMappingDto, AppError> {
        require_admin(actor.role)?;
        let entity_type = ExternalEntityType::parse(&request.entity_type)?;
        let match_type = request
            .match_type
            .as_deref()
            .map(MappingMatchType::parse)
            .transpose()?
            .unwrap_or(MappingMatchType::Manual);
        let confidence_raw = match request.confidence {
            Some(value) => confidence_to_raw(&value)?,
            None if match_type == MappingMatchType::Manual => 10_000,
            None => {
                return Err(AppError::validation(
                    "自动匹配类型必须提供 confidence（0.0000-1.0000）",
                ));
            }
        };
        let mapping = ExternalMapping::new(
            actor.tenant_id,
            entity_type,
            request.source_system,
            request.source_code,
            request.target_id,
            match_type,
            confidence_raw,
        )?;
        let saved = self.repository.bind(&mapping, idempotency_key).await?;
        Ok(mapping_dto(saved))
    }

    pub async fn unbind(
        &self,
        actor: ActorContext,
        id: ExternalMappingId,
        idempotency_key: &str,
    ) -> Result<(), AppError> {
        require_admin(actor.role)?;
        self.repository
            .unbind(actor.tenant_id, id, idempotency_key)
            .await?;
        Ok(())
    }
}

pub fn mapping_dto(mapping: ExternalMapping) -> ExternalMappingDto {
    let confidence = format!("{:.4}", Decimal::new(i64::from(mapping.confidence_raw), 4));
    ExternalMappingDto {
        id: mapping.id.as_uuid(),
        entity_type: mapping.entity_type.as_str().to_string(),
        source_system: mapping.source_system,
        source_code: mapping.source_code,
        target_id: mapping.target_id,
        match_type: mapping.match_type.as_str().to_string(),
        confidence,
        batch_id: mapping.batch_id,
        created_at: mapping.created_at,
    }
}

fn confidence_to_raw(value: &str) -> Result<i32, AppError> {
    let decimal = value
        .trim()
        .parse::<Decimal>()
        .map_err(|_| AppError::validation("置信度必须是 0.0000-1.0000 的十进制数"))?;
    let scaled = decimal * Decimal::from(10_000);
    if scaled.fract() != Decimal::ZERO {
        return Err(AppError::validation("置信度最多支持四位小数"));
    }
    let raw = scaled
        .to_i32()
        .ok_or_else(|| AppError::validation("置信度必须在 0.0000 到 1.0000 之间"))?;
    if !(0..=10_000).contains(&raw) {
        return Err(AppError::validation("置信度必须在 0.0000 到 1.0000 之间"));
    }
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use async_trait::async_trait;
    use jxc_contracts::BindExternalMappingRequest;
    use tokio::sync::Mutex;
    use uuid::Uuid;

    use super::*;

    #[derive(Default)]
    struct MemoryMappingRepository {
        rows: Mutex<BTreeMap<(Uuid, String, String, String), ExternalMapping>>,
        keys: Mutex<BTreeMap<(Uuid, String), (String, String)>>,
    }

    #[async_trait]
    impl ExternalMappingRepository for MemoryMappingRepository {
        async fn find_by_source(
            &self,
            tenant_id: TenantId,
            entity_type: ExternalEntityType,
            source_system: &str,
            source_code: &str,
        ) -> Result<Option<ExternalMapping>, DomainError> {
            Ok(self
                .rows
                .lock()
                .await
                .get(&(
                    tenant_id.as_uuid(),
                    entity_type.as_str().into(),
                    source_system.into(),
                    source_code.into(),
                ))
                .cloned())
        }

        async fn get(
            &self,
            _tenant_id: TenantId,
            _id: ExternalMappingId,
        ) -> Result<Option<ExternalMapping>, DomainError> {
            unreachable!()
        }

        async fn list(
            &self,
            tenant_id: TenantId,
            filter: ExternalMappingFilter,
        ) -> Result<Page<ExternalMapping>, DomainError> {
            let items = self
                .rows
                .lock()
                .await
                .values()
                .filter(|row| row.tenant_id == tenant_id)
                .filter(|row| {
                    filter
                        .entity_type
                        .is_none_or(|kind| row.entity_type == kind)
                })
                .cloned()
                .collect::<Vec<_>>();
            let total = items.len() as i64;
            let start = filter.offset.max(0) as usize;
            let items = items
                .into_iter()
                .skip(start)
                .take(filter.limit.max(1) as usize)
                .collect();
            Ok(Page { items, total })
        }

        async fn bind(
            &self,
            mapping: &ExternalMapping,
            key: &str,
        ) -> Result<ExternalMapping, DomainError> {
            let source = (
                mapping.tenant_id.as_uuid(),
                mapping.entity_type.as_str().into(),
                mapping.source_system.clone(),
                mapping.source_code.clone(),
            );
            let mut keys = self.keys.lock().await;
            let key_id = (mapping.tenant_id.as_uuid(), key.into());
            if let Some((operation, reference)) = keys.get(&key_id) {
                if operation != "bind" || reference != &mapping.source_reference() {
                    return Err(DomainError::conflict("幂等键已用于其他操作或来源"));
                }
                return self
                    .rows
                    .lock()
                    .await
                    .get(&source)
                    .cloned()
                    .ok_or_else(|| DomainError::conflict("首次绑定结果不存在"));
            }
            let mut rows = self.rows.lock().await;
            if let Some(existing) = rows.get(&source) {
                if existing.target_id != mapping.target_id {
                    return Err(DomainError::conflict("来源编码已绑定到其他目标"));
                }
                keys.insert(key_id, ("bind".into(), mapping.source_reference()));
                return Ok(existing.clone());
            }
            rows.insert(source, mapping.clone());
            keys.insert(key_id, ("bind".into(), mapping.source_reference()));
            Ok(mapping.clone())
        }

        async fn unbind(
            &self,
            tenant_id: TenantId,
            id: ExternalMappingId,
            key: &str,
        ) -> Result<(), DomainError> {
            let mut keys = self.keys.lock().await;
            let key_id = (tenant_id.as_uuid(), key.into());
            if let Some((operation, reference)) = keys.get(&key_id) {
                if operation != "unbind" || reference != &id.to_string() {
                    return Err(DomainError::conflict("幂等键已用于其他操作或映射"));
                }
                return Ok(());
            }
            let mut rows = self.rows.lock().await;
            let source = rows
                .iter()
                .find(|(_, row)| row.tenant_id == tenant_id && row.id == id)
                .map(|(source, _)| source.clone())
                .ok_or_else(|| DomainError::not_found("映射不存在"))?;
            rows.remove(&source);
            keys.insert(key_id, ("unbind".into(), id.to_string()));
            Ok(())
        }
    }

    fn actor(role: Role) -> ActorContext {
        ActorContext {
            tenant_id: TenantId::new(),
            user_id: UserId::new(),
            role,
        }
    }

    fn request(target_id: Uuid) -> BindExternalMappingRequest {
        BindExternalMappingRequest {
            entity_type: "sku".into(),
            source_system: " shopify ".into(),
            source_code: " SKU-001 ".into(),
            target_id,
            match_type: None,
            confidence: None,
        }
    }

    #[tokio::test]
    async fn bind_replay_conflict_and_unbind_follow_idempotent_rules() {
        let repository = Arc::new(MemoryMappingRepository::default());
        let service = ExternalMappingService::new(repository);
        let admin = actor(Role::Admin);
        let target = Uuid::now_v7();

        let first = service
            .bind(admin, request(target), "mapping-bind-001")
            .await
            .unwrap();
        assert_eq!(first.source_system, "shopify");
        assert_eq!(first.source_code, "SKU-001");
        assert_eq!(first.match_type, "manual");
        assert_eq!(first.confidence, "1.0000");

        let replay = service
            .bind(admin, request(target), "mapping-bind-001")
            .await
            .unwrap();
        assert_eq!(replay.id, first.id);

        let same_source_new_key = service
            .bind(admin, request(target), "mapping-bind-002")
            .await
            .unwrap();
        assert_eq!(same_source_new_key.id, first.id);

        let conflict = service
            .bind(admin, request(Uuid::now_v7()), "mapping-bind-003")
            .await;
        assert!(matches!(
            conflict,
            Err(AppError::Conflict(_) | AppError::Domain(DomainError::Conflict(_)))
        ));

        let forbidden = service
            .bind(actor(Role::Sales), request(target), "mapping-bind-004")
            .await;
        assert!(matches!(forbidden, Err(AppError::Forbidden)));

        let found = service
            .find_by_source(admin, "sku".into(), "shopify".into(), "SKU-001".into())
            .await
            .unwrap();
        assert_eq!(found.id, first.id);
        let page = service
            .list(
                admin,
                Some("sku".into()),
                Some("shopify".into()),
                Some(target),
                50,
                0,
            )
            .await
            .unwrap();
        assert_eq!(page.total, 1);

        service
            .unbind(admin, first.id.into(), "mapping-unbind-001")
            .await
            .unwrap();
        service
            .unbind(admin, first.id.into(), "mapping-unbind-001")
            .await
            .unwrap();
        assert!(
            service
                .find_by_source(admin, "sku".into(), "shopify".into(), "SKU-001".into())
                .await
                .is_err()
        );
        assert!(
            service
                .unbind(admin, first.id.into(), "mapping-unbind-002")
                .await
                .is_err()
        );
    }

    #[test]
    fn confidence_uses_fixed_point_and_rejects_noise() {
        assert_eq!(super::confidence_to_raw("0.9500").unwrap(), 9_500);
        assert_eq!(super::confidence_to_raw("1").unwrap(), 10_000);
        assert!(super::confidence_to_raw("0.95001").is_err());
        assert!(super::confidence_to_raw("1.0001").is_err());
    }
}
