use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::{ConnectInfo, Request, State},
    http::{StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use jxc_contracts::ApiError;
use jxc_infrastructure::RedisRateLimitStore;
use tokio::sync::Semaphore;

use crate::state::AppState;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum RequestKind {
    Login,
    Read,
    Write,
}

impl RequestKind {
    fn limit(self) -> u32 {
        match self {
            Self::Login => 10,
            Self::Read => 600,
            Self::Write => 300,
        }
    }

    fn timeout(self) -> Duration {
        match self {
            Self::Login => Duration::from_secs(5),
            Self::Read => Duration::from_secs(10),
            Self::Write => Duration::from_secs(15),
        }
    }

    fn concurrency(self) -> usize {
        match self {
            Self::Login => 16,
            Self::Read => 128,
            Self::Write => 64,
        }
    }
}

#[derive(Debug)]
struct Window {
    started_at: Instant,
    count: u32,
}

pub struct RateLimiter {
    windows: Mutex<HashMap<(String, RequestKind), Window>>,
    login: Arc<Semaphore>,
    read: Arc<Semaphore>,
    write: Arc<Semaphore>,
    redis: Option<RedisRateLimitStore>,
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl RateLimiter {
    pub fn new() -> Self {
        Self {
            windows: Mutex::new(HashMap::new()),
            login: Arc::new(Semaphore::new(RequestKind::Login.concurrency())),
            read: Arc::new(Semaphore::new(RequestKind::Read.concurrency())),
            write: Arc::new(Semaphore::new(RequestKind::Write.concurrency())),
            redis: None,
        }
    }

    pub fn with_redis(mut self, redis: Option<RedisRateLimitStore>) -> Self {
        self.redis = redis;
        self
    }

    async fn check(&self, client: &str, kind: RequestKind) -> bool {
        if let Some(redis) = &self.redis {
            let key = format!("jxc:rate_limit:{kind:?}:{client}");
            match redis.increment(&key, kind.limit()).await {
                Ok(allowed) => return allowed,
                Err(error) => {
                    tracing::warn!(%error, "Redis rate limit failed; falling back to local limit");
                }
            }
        }
        self.check_local(client, kind)
    }

    fn check_local(&self, client: &str, kind: RequestKind) -> bool {
        let now = Instant::now();
        let mut windows = self
            .windows
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if windows.len() > 10_000 {
            windows.retain(|_, window| {
                now.duration_since(window.started_at) < Duration::from_secs(60)
            });
        }
        let window = windows.entry((client.to_owned(), kind)).or_insert(Window {
            started_at: now,
            count: 0,
        });
        if now.duration_since(window.started_at) >= Duration::from_secs(60) {
            window.started_at = now;
            window.count = 0;
        }
        if window.count >= kind.limit() {
            return false;
        }
        window.count += 1;
        true
    }

    #[cfg(test)]
    fn permits(&self, client: &str, kind: RequestKind, count: u32) -> bool {
        (0..count).all(|_| self.check_local(client, kind))
    }

    fn semaphore(&self, kind: RequestKind) -> Arc<Semaphore> {
        match kind {
            RequestKind::Login => self.login.clone(),
            RequestKind::Read => self.read.clone(),
            RequestKind::Write => self.write.clone(),
        }
    }
}

pub async fn rate_limit_middleware(
    State(state): State<AppState>,
    ConnectInfo(address): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if path == "/health/live" || path == "/health/ready" {
        return next.run(request).await;
    }
    let kind = if path == "/api/auth/login" {
        RequestKind::Login
    } else if request.method() == axum::http::Method::GET {
        RequestKind::Read
    } else {
        RequestKind::Write
    };
    if !state
        .rate_limiter
        .check(&address.ip().to_string(), kind)
        .await
    {
        return limited_response("请求过于频繁，请稍后重试");
    }
    let Ok(_permit) = state.rate_limiter.semaphore(kind).try_acquire_owned() else {
        return limited_response("当前请求量较高，请稍后重试");
    };
    match tokio::time::timeout(kind.timeout(), next.run(request)).await {
        Ok(response) => response,
        Err(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            Json(ApiError::new("REQUEST_TIMEOUT", "请求处理超时")),
        )
            .into_response(),
    }
}

fn limited_response(message: &str) -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(header::RETRY_AFTER, "1")],
        Json(ApiError::new("RATE_LIMITED", message)),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::{RateLimiter, RequestKind};

    #[tokio::test]
    async fn login_limit_is_enforced_per_client_and_kind() {
        let limiter = RateLimiter::new();
        assert!(limiter.permits("127.0.0.1", RequestKind::Login, 10));
        assert!(!limiter.check("127.0.0.1", RequestKind::Login).await);
        assert!(limiter.check("127.0.0.2", RequestKind::Login).await);
        assert!(limiter.check("127.0.0.1", RequestKind::Read).await);
    }
}
