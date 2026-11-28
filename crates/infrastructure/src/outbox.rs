use async_trait::async_trait;
use serde_json::Value;
use sqlx::FromRow;
use uuid::Uuid;

use jxc_application::{AppError, OutboxMessage, OutboxRepository};

#[derive(Debug, FromRow)]
struct OutboxRow {
    id: Uuid,
    event_name: String,
    payload: Value,
    attempts: i32,
}

pub struct PgOutboxRepository {
    pool: sqlx::PgPool,
}

impl PgOutboxRepository {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl OutboxRepository for PgOutboxRepository {
    async fn fetch_pending(&self, limit: i64) -> Result<Vec<OutboxMessage>, AppError> {
        let rows = sqlx::query_as::<_, OutboxRow>(
            r#"SELECT id, event_name, payload, attempts
               FROM outbox_events
               WHERE status IN ('pending', 'failed') AND attempts < 10
                 AND NOT EXISTS (
                     SELECT 1 FROM outbox_processed_events processed
                     WHERE processed.event_id = outbox_events.id
                 )
               ORDER BY created_at
               LIMIT $1"#,
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|error| AppError::infrastructure(error.to_string()))?;
        Ok(rows
            .into_iter()
            .map(|row| OutboxMessage {
                id: row.id.to_string(),
                event_name: row.event_name,
                payload: row.payload.to_string(),
                attempts: row.attempts,
            })
            .collect())
    }

    async fn mark_processed(&self, id: &str) -> Result<(), AppError> {
        let id = Uuid::parse_str(id)
            .map_err(|error| AppError::infrastructure(format!("无效 Outbox ID: {error}")))?;
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        sqlx::query(
            "INSERT INTO outbox_processed_events (event_id) VALUES ($1) ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .execute(&mut *transaction)
        .await
        .map_err(|error| AppError::infrastructure(error.to_string()))?;
        sqlx::query(
            "UPDATE outbox_events SET status='processed', processed_at=NOW(), last_error=NULL WHERE id=$1",
        )
        .bind(id)
        .execute(&mut *transaction)
        .await
        .map_err(|error| AppError::infrastructure(error.to_string()))?;
        transaction
            .commit()
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        Ok(())
    }

    async fn mark_failed(&self, id: &str, error: &str) -> Result<(), AppError> {
        let id = Uuid::parse_str(id).map_err(|parse_error| {
            AppError::infrastructure(format!("无效 Outbox ID: {parse_error}"))
        })?;
        sqlx::query(
            r#"UPDATE outbox_events
               SET status='failed', attempts=attempts+1, last_error=$2
               WHERE id=$1"#,
        )
        .bind(id)
        .bind(error)
        .execute(&self.pool)
        .await
        .map_err(|database_error| AppError::infrastructure(database_error.to_string()))?;
        Ok(())
    }
}
