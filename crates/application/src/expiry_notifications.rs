use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use jxc_contracts::{
    ExpiryAlertDto, ExpiryAlertSummaryDto, ExpiryWebhookConfigDto, SaveExpiryWebhookConfigRequest,
};
use jxc_domain::{TenantId, UserId, WarehouseId, WarehouseScopeRepository};
use serde::{Deserialize, Serialize};

use crate::{ActorContext, AppError, require_admin};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpiryWebhookConfig {
    pub tenant_id: TenantId,
    pub enabled: bool,
    pub endpoint_url: String,
    pub signing_secret: String,
    pub updated_at: DateTime<Utc>,
}

/// Engine-specific transactional scanner and notification persistence.
#[async_trait::async_trait]
pub trait ExpiryNotificationRepository: Send + Sync {
    /// Scans all tenants, creates/updates alerts and writes matching outbox
    /// events in the same database transaction. Returns the number of events.
    async fn scan_expiry_alerts(&self, now: DateTime<Utc>) -> Result<u64, AppError>;

    #[allow(clippy::too_many_arguments)]
    async fn list_alerts(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        warehouse_ids: &BTreeSet<WarehouseId>,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<ExpiryAlertDto>, i64), AppError>;

    async fn alert_summary(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        warehouse_ids: &BTreeSet<WarehouseId>,
    ) -> Result<ExpiryAlertSummaryDto, AppError>;

    async fn mark_read(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        alert_id: uuid::Uuid,
        warehouse_ids: &BTreeSet<WarehouseId>,
    ) -> Result<(), AppError>;

    async fn mark_all_read(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        warehouse_ids: &BTreeSet<WarehouseId>,
    ) -> Result<u64, AppError>;

    #[allow(clippy::too_many_arguments)]
    async fn handle_alert(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        alert_id: uuid::Uuid,
        remark: &str,
        idempotency_key: &str,
        warehouse_ids: &BTreeSet<WarehouseId>,
        now: DateTime<Utc>,
    ) -> Result<ExpiryAlertDto, AppError>;

    async fn webhook_config(
        &self,
        tenant_id: TenantId,
    ) -> Result<Option<ExpiryWebhookConfig>, AppError>;

    #[allow(clippy::too_many_arguments)]
    async fn save_webhook_config(
        &self,
        tenant_id: TenantId,
        user_id: UserId,
        enabled: bool,
        endpoint_url: &str,
        signing_secret: Option<&str>,
        idempotency_key: &str,
        now: DateTime<Utc>,
    ) -> Result<ExpiryWebhookConfig, AppError>;
}

pub struct ExpiryNotificationService {
    repository: std::sync::Arc<dyn ExpiryNotificationRepository>,
    scopes: std::sync::Arc<dyn WarehouseScopeRepository>,
}

impl ExpiryNotificationService {
    pub fn new(
        repository: std::sync::Arc<dyn ExpiryNotificationRepository>,
        scopes: std::sync::Arc<dyn WarehouseScopeRepository>,
    ) -> Self {
        Self { repository, scopes }
    }

    async fn readable_warehouses(
        &self,
        actor: &ActorContext,
    ) -> Result<BTreeSet<WarehouseId>, AppError> {
        let access = self
            .scopes
            .effective_access(actor.tenant_id, actor.user_id, actor.role)
            .await?;
        Ok(access
            .into_iter()
            .filter(|item| item.effective_read())
            .map(|item| item.warehouse_id)
            .collect())
    }

    pub async fn list(
        &self,
        actor: ActorContext,
        status: Option<String>,
        limit: i64,
        offset: i64,
    ) -> Result<jxc_contracts::Page<ExpiryAlertDto>, AppError> {
        let status = status
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty());
        if status
            .as_deref()
            .is_some_and(|value| !matches!(value, "open" | "handled" | "resolved"))
        {
            return Err(AppError::validation(
                "预警状态必须是 open、handled 或 resolved",
            ));
        }
        let limit = limit.clamp(1, 200);
        let offset = offset.max(0);
        let warehouses = self.readable_warehouses(&actor).await?;
        if warehouses.is_empty() {
            return Ok(jxc_contracts::Page::new(Vec::new(), 0, limit, offset));
        }
        let (items, total) = self
            .repository
            .list_alerts(
                actor.tenant_id,
                actor.user_id,
                &warehouses,
                status.as_deref(),
                limit,
                offset,
            )
            .await?;
        Ok(jxc_contracts::Page::new(items, total, limit, offset))
    }

    pub async fn summary(&self, actor: ActorContext) -> Result<ExpiryAlertSummaryDto, AppError> {
        let warehouses = self.readable_warehouses(&actor).await?;
        if warehouses.is_empty() {
            return Ok(ExpiryAlertSummaryDto {
                unread: 0,
                expired_unread: 0,
                expiring_unread: 0,
            });
        }
        self.repository
            .alert_summary(actor.tenant_id, actor.user_id, &warehouses)
            .await
    }

    pub async fn mark_read(&self, actor: ActorContext, id: uuid::Uuid) -> Result<(), AppError> {
        let warehouses = self.readable_warehouses(&actor).await?;
        if warehouses.is_empty() {
            return Err(AppError::Forbidden);
        }
        self.repository
            .mark_read(actor.tenant_id, actor.user_id, id, &warehouses)
            .await
    }

    pub async fn mark_all_read(&self, actor: ActorContext) -> Result<u64, AppError> {
        let warehouses = self.readable_warehouses(&actor).await?;
        if warehouses.is_empty() {
            return Ok(0);
        }
        self.repository
            .mark_all_read(actor.tenant_id, actor.user_id, &warehouses)
            .await
    }

    pub async fn handle(
        &self,
        actor: ActorContext,
        id: uuid::Uuid,
        remark: String,
        idempotency_key: &str,
    ) -> Result<ExpiryAlertDto, AppError> {
        if !actor.role.can_manage_inventory() {
            return Err(AppError::Forbidden);
        }
        let remark = remark.trim();
        if remark.is_empty() || remark.chars().count() > 500 {
            return Err(AppError::validation("处理备注必填且不能超过 500 个字符"));
        }
        let warehouses = self.readable_warehouses(&actor).await?;
        if warehouses.is_empty() {
            return Err(AppError::Forbidden);
        }
        self.repository
            .handle_alert(
                actor.tenant_id,
                actor.user_id,
                id,
                remark,
                idempotency_key,
                &warehouses,
                Utc::now(),
            )
            .await
    }

    pub async fn scan(&self, actor: ActorContext) -> Result<u64, AppError> {
        require_admin(actor.role)?;
        self.repository.scan_expiry_alerts(Utc::now()).await
    }

    pub async fn webhook_config(
        &self,
        actor: ActorContext,
    ) -> Result<ExpiryWebhookConfigDto, AppError> {
        require_admin(actor.role)?;
        let config = self.repository.webhook_config(actor.tenant_id).await?;
        Ok(match config {
            Some(config) => ExpiryWebhookConfigDto {
                enabled: config.enabled,
                endpoint_url: config.endpoint_url,
                has_signing_secret: !config.signing_secret.is_empty(),
                updated_at: Some(config.updated_at),
            },
            None => ExpiryWebhookConfigDto {
                enabled: false,
                endpoint_url: String::new(),
                has_signing_secret: false,
                updated_at: None,
            },
        })
    }

    pub async fn save_webhook_config(
        &self,
        actor: ActorContext,
        request: SaveExpiryWebhookConfigRequest,
        idempotency_key: &str,
    ) -> Result<ExpiryWebhookConfigDto, AppError> {
        require_admin(actor.role)?;
        let endpoint_url = request.endpoint_url.trim();
        if request.enabled || !endpoint_url.is_empty() {
            validate_webhook_url(endpoint_url)?;
        }
        let secret = request.signing_secret.as_deref().map(str::trim);
        if secret.is_some_and(|value| !value.is_empty() && value.chars().count() > 500) {
            return Err(AppError::validation("Webhook 签名密钥不能超过 500 个字符"));
        }
        if request.enabled
            && secret.unwrap_or_default().is_empty()
            && self
                .repository
                .webhook_config(actor.tenant_id)
                .await?
                .is_none_or(|config| config.signing_secret.is_empty())
        {
            return Err(AppError::validation(
                "启用 Webhook 前必须配置签名密钥（至少 16 个字符）",
            ));
        }
        if let Some(secret) = secret.filter(|value| !value.is_empty())
            && secret.chars().count() < 16
        {
            return Err(AppError::validation("Webhook 签名密钥至少需要 16 个字符"));
        }
        let config = self
            .repository
            .save_webhook_config(
                actor.tenant_id,
                actor.user_id,
                request.enabled,
                endpoint_url,
                secret,
                idempotency_key,
                Utc::now(),
            )
            .await?;
        Ok(ExpiryWebhookConfigDto {
            enabled: config.enabled,
            endpoint_url: config.endpoint_url,
            has_signing_secret: !config.signing_secret.is_empty(),
            updated_at: Some(config.updated_at),
        })
    }
}

pub fn validate_webhook_url(value: &str) -> Result<(), AppError> {
    if value.is_empty() || value.len() > 2000 {
        return Err(AppError::validation("Webhook URL 长度必须为 1 到 2000"));
    }
    let authority = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
        .ok_or_else(|| AppError::validation("Webhook URL 仅支持绝对 HTTP(S) 地址"))?
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    if authority.is_empty() || authority.contains('@') || value.chars().any(char::is_whitespace) {
        return Err(AppError::validation(
            "Webhook URL 必须包含有效主机且不能内嵌凭据或空白字符",
        ));
    }
    let host = if let Some(rest) = authority.strip_prefix('[') {
        let Some(end) = rest.find(']') else {
            return Err(AppError::validation("Webhook IPv6 主机格式无效"));
        };
        let port = &rest[end + 1..];
        if !port.is_empty() && !port.starts_with(':') {
            return Err(AppError::validation("Webhook 主机端口格式无效"));
        }
        if port.len() > 1 && !valid_port(&port[1..]) {
            return Err(AppError::validation("Webhook 端口必须是 1 到 65535"));
        }
        &rest[..end]
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        if authority.matches(':').count() != 1 || !valid_port(port) {
            return Err(AppError::validation("Webhook 端口必须是 1 到 65535"));
        }
        host
    } else {
        authority
    };
    if host.is_empty() || host == "." || host.contains('/') {
        return Err(AppError::validation("Webhook 主机不能为空"));
    }
    Ok(())
}

fn valid_port(value: &str) -> bool {
    value.parse::<u16>().is_ok_and(|port| port > 0)
}

#[cfg(test)]
mod tests {
    use super::validate_webhook_url;

    #[test]
    fn webhook_url_validation_accepts_local_gateways_and_rejects_malformed_urls() {
        for valid in [
            "https://example.com/hooks/jxc",
            "http://127.0.0.1:8080/hook",
            "http://[::1]:9000/hook",
            "http://erp-intranet/hook",
        ] {
            validate_webhook_url(valid).unwrap();
        }
        for invalid in [
            "ftp://example.com/hook",
            "https://user:pass@example.com/hook",
            "http://",
            "http://:8080/hook",
            "http://example.com:0/hook",
            "http://example.com:70000/hook",
            "http://exa mple.com/hook",
        ] {
            assert!(validate_webhook_url(invalid).is_err(), "应拒绝 {invalid}");
        }
    }
}
