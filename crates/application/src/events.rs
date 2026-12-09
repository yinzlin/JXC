use std::sync::Arc;

use async_trait::async_trait;

use jxc_domain::DomainEvent;

use crate::AppError;

#[async_trait]
pub trait DomainEventHandler: Send + Sync {
    fn supports(&self, event_name: &str) -> bool;
    async fn handle(&self, event: &DomainEvent, event_id: &str) -> Result<(), AppError>;
}

#[derive(Debug, Clone)]
pub struct OutboxMessage {
    pub id: String,
    pub event_name: String,
    pub payload: String,
    pub attempts: i32,
}

#[async_trait]
pub trait OutboxRepository: Send + Sync {
    async fn fetch_pending(&self, limit: i64) -> Result<Vec<OutboxMessage>, AppError>;
    async fn mark_processed(&self, id: &str) -> Result<(), AppError>;
    async fn mark_failed(&self, id: &str, error: &str) -> Result<(), AppError>;
}

pub struct OutboxDispatcher<R> {
    repository: R,
    handlers: Vec<Arc<dyn DomainEventHandler>>,
}

impl<R> OutboxDispatcher<R> {
    pub fn new(repository: R, handlers: Vec<Arc<dyn DomainEventHandler>>) -> Self {
        Self {
            repository,
            handlers,
        }
    }
}

impl<R> OutboxDispatcher<R>
where
    R: OutboxRepository,
{
    pub async fn dispatch_once(&self) -> Result<usize, AppError> {
        let messages = self.repository.fetch_pending(100).await?;
        let mut processed = 0;
        for message in messages {
            let event: DomainEvent = match serde_json::from_str(&message.payload) {
                Ok(event) => event,
                Err(error) => {
                    let error_message = format!("无效 Outbox 事件: {error}");
                    self.repository
                        .mark_failed(&message.id, &error_message)
                        .await?;
                    continue;
                }
            };
            let mut failure = None;
            for handler in &self.handlers {
                if handler.supports(&message.event_name)
                    && let Err(error) = handler.handle(&event, &message.id).await
                {
                    failure = Some(error.to_string());
                    break;
                }
            }
            match failure {
                Some(error) => self.repository.mark_failed(&message.id, &error).await?,
                None => {
                    self.repository.mark_processed(&message.id).await?;
                    processed += 1;
                }
            }
        }
        Ok(processed)
    }
}
