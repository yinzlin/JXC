use async_trait::async_trait;
use hmac::{Hmac, KeyInit, Mac};
use jxc_application::{
    AppError, DomainEventHandler, ExpiryNotificationRepository, validate_webhook_url,
};
use jxc_domain::DomainEvent;
use sha2::Sha256;

pub struct ExpiryWebhookHandler {
    repository: std::sync::Arc<dyn ExpiryNotificationRepository>,
    http: reqwest::Client,
}

impl ExpiryWebhookHandler {
    pub fn new(repository: std::sync::Arc<dyn ExpiryNotificationRepository>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("reqwest client with fixed timeout");
        Self { repository, http }
    }
}

#[async_trait]
impl DomainEventHandler for ExpiryWebhookHandler {
    fn supports(&self, event_name: &str) -> bool {
        event_name == "stock.expiry_alert.raised"
    }

    async fn handle(&self, event: &DomainEvent, event_id: &str) -> Result<(), AppError> {
        let tenant_id = event.tenant_id();
        let Some(config) = self.repository.webhook_config(tenant_id).await? else {
            return Ok(());
        };
        if !config.enabled || config.endpoint_url.trim().is_empty() {
            return Ok(());
        }
        validate_webhook_url(&config.endpoint_url)?;
        if config.signing_secret.is_empty() {
            return Err(AppError::conflict("效期 Webhook 已启用但未配置签名密钥"));
        }

        let timestamp = chrono::Utc::now().timestamp();
        let body = serde_json::json!({
            "id": event_id,
            "event": event.event_name(),
            "timestamp": timestamp,
            "data": event,
        });
        let body = serde_json::to_vec(&body)
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        let mut mac = Hmac::<Sha256>::new_from_slice(config.signing_secret.as_bytes())
            .map_err(|error| AppError::infrastructure(format!("HMAC 密钥无效: {error}")))?;
        mac.update(timestamp.to_string().as_bytes());
        mac.update(b".");
        mac.update(event_id.as_bytes());
        mac.update(b".");
        mac.update(&body);
        let signature = hex_encode(&mac.finalize().into_bytes());
        let response = self
            .http
            .post(config.endpoint_url)
            .header("content-type", "application/json")
            .header("user-agent", "JXC-Expiry-Webhook/1.0")
            .header("x-jxc-event-id", event_id)
            .header("x-jxc-event", event.event_name())
            .header("x-jxc-timestamp", timestamp.to_string())
            .header("x-jxc-signature", format!("sha256={signature}"))
            .body(body)
            .send()
            .await
            .map_err(|error| AppError::infrastructure(format!("Webhook 请求失败: {error}")))?;
        let status = response.status();
        if !(200..300).contains(&status.as_u16()) {
            return Err(AppError::infrastructure(format!(
                "Webhook 返回 HTTP {status}"
            )));
        }
        Ok(())
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(char::from(HEX[(byte >> 4) as usize]));
        output.push(char::from(HEX[(byte & 0x0f) as usize]));
    }
    output
}
