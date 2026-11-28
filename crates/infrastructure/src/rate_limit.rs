use std::time::Duration;

use jxc_application::{AppError, RateLimitStore};
use redis::aio::ConnectionManager;
use tokio::sync::Semaphore;
use tracing::warn;

/// Redis 仅用于跨实例限流加速；连接失败时调用方必须回退到本地限流。
#[derive(Clone)]
pub struct RedisRateLimitStore {
    connection: ConnectionManager,
    permits: std::sync::Arc<Semaphore>,
}

impl RedisRateLimitStore {
    pub async fn connect(url: &str, max_connections: usize) -> Option<Self> {
        let client = redis::Client::open(url).ok()?;
        let connection =
            match tokio::time::timeout(Duration::from_millis(500), ConnectionManager::new(client))
                .await
            {
                Ok(Ok(connection)) => connection,
                Ok(Err(error)) => {
                    warn!(%error, "Redis connection failed; using local rate limiting");
                    return None;
                }
                Err(_) => {
                    warn!("Redis connection timed out; using local rate limiting");
                    return None;
                }
            };
        Some(Self {
            connection,
            permits: std::sync::Arc::new(Semaphore::new(max_connections.max(1))),
        })
    }

    pub async fn increment(&self, key: &str, limit: u32) -> Result<bool, redis::RedisError> {
        let _permit = tokio::time::timeout(Duration::from_millis(250), self.permits.acquire())
            .await
            .map_err(|_| {
                redis::RedisError::from((redis::ErrorKind::IoError, "Redis permit timeout"))
            })?
            .map_err(|_| {
                redis::RedisError::from((redis::ErrorKind::IoError, "Redis semaphore closed"))
            })?;
        let mut connection = self.connection.clone();
        let script = redis::Script::new(
            "local count = redis.call('INCR', KEYS[1]); \
             if count == 1 then redis.call('EXPIRE', KEYS[1], ARGV[1]) end; \
             return count",
        );
        let mut invocation = script.key(key);
        invocation.arg(60_i64);
        let count: i64 = tokio::time::timeout(
            Duration::from_millis(250),
            invocation.invoke_async(&mut connection),
        )
        .await
        .map_err(|_| {
            redis::RedisError::from((redis::ErrorKind::IoError, "Redis command timeout"))
        })??;
        Ok(count <= i64::from(limit))
    }
}

#[async_trait::async_trait]
impl RateLimitStore for RedisRateLimitStore {
    async fn increment(&self, key: &str, limit: u32) -> Result<bool, AppError> {
        RedisRateLimitStore::increment(self, key, limit)
            .await
            .map_err(|error| AppError::infrastructure(error.to_string()))
    }
}
