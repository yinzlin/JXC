use async_trait::async_trait;
use sqlx::{Row, SqlitePool};
use uuid::Uuid;

use jxc_application::{AppError, OutboxMessage, OutboxRepository};

pub struct SqliteOutboxRepository {
    pool: SqlitePool,
}

impl SqliteOutboxRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl OutboxRepository for SqliteOutboxRepository {
    async fn fetch_pending(&self, limit: i64) -> Result<Vec<OutboxMessage>, AppError> {
        let rows = sqlx::query(
            r#"SELECT id, event_name, payload, attempts
               FROM outbox_events
               WHERE status IN ('pending', 'failed') AND attempts < 10
                 AND NOT EXISTS (
                     SELECT 1 FROM outbox_processed_events processed
                     WHERE processed.event_id = outbox_events.id
                 )
               ORDER BY created_at, id
               LIMIT ?1"#,
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|error| AppError::infrastructure(error.to_string()))?;

        Ok(rows
            .into_iter()
            .map(|row| {
                Ok(OutboxMessage {
                    id: row
                        .try_get("id")
                        .map_err(|error| AppError::infrastructure(error.to_string()))?,
                    event_name: row
                        .try_get("event_name")
                        .map_err(|error| AppError::infrastructure(error.to_string()))?,
                    payload: row
                        .try_get("payload")
                        .map_err(|error| AppError::infrastructure(error.to_string()))?,
                    attempts: i32::try_from(
                        row.try_get::<i64, _>("attempts")
                            .map_err(|error| AppError::infrastructure(error.to_string()))?,
                    )
                    .map_err(|error| AppError::infrastructure(error.to_string()))?,
                })
            })
            .collect::<Result<Vec<_>, AppError>>()?)
    }

    async fn mark_processed(&self, id: &str) -> Result<(), AppError> {
        let id = Uuid::parse_str(id)
            .map_err(|error| AppError::infrastructure(format!("无效 Outbox ID: {error}")))?;
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        sqlx::query("INSERT OR IGNORE INTO outbox_processed_events (event_id) VALUES (?1)")
            .bind(id.to_string())
            .execute(&mut *transaction)
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))?;
        sqlx::query(
            "UPDATE outbox_events SET status='processed', processed_at=?2, last_error=NULL WHERE id=?1",
        )
        .bind(id.to_string())
        .bind(super::support::timestamp(chrono::Utc::now()))
        .execute(&mut *transaction)
        .await
        .map_err(|error| AppError::infrastructure(error.to_string()))?;
        transaction
            .commit()
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))
    }

    async fn mark_failed(&self, id: &str, error: &str) -> Result<(), AppError> {
        let id = Uuid::parse_str(id)
            .map_err(|error| AppError::infrastructure(format!("无效 Outbox ID: {error}")))?;
        sqlx::query(
            "UPDATE outbox_events SET status='failed', attempts=attempts+1, last_error=?2 WHERE id=?1",
        )
        .bind(id.to_string())
        .bind(error)
        .execute(&self.pool)
        .await
        .map_err(|error| AppError::infrastructure(error.to_string()))?;
        Ok(())
    }
}
