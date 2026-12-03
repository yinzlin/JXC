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
use jxc_application::RateLimitStore;
use jxc_contracts::ApiError;
use tokio::sync::Semaphore;

use crate::state::AppState;

#[derive(Debug, Clone, Copy, Eq, Hash, PartialEq)]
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

#[derive(Default)]
pub struct LocalRateLimitStore {
    windows: Mutex<HashMap<String, Window>>,
}

#[async_trait::async_trait]
impl RateLimitStore for LocalRateLimitStore {
    async fn increment(&self, key: &str, limit: u32) -> Result<bool, jxc_application::AppError> {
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
        let window = windows.entry(key.to_owned()).or_insert(Window {
            started_at: now,
            count: 0,
        });
        if now.duration_since(window.started_at) >= Duration::from_secs(60) {
            window.started_at = now;
            window.count = 0;
        }
        if window.count >= limit {
            return Ok(false);
        }
        window.count += 1;
        Ok(true)
    }
}

pub struct RateLimiter {
    store: Arc<dyn RateLimitStore>,
    fallback: Arc<LocalRateLimitStore>,
    login: Arc<Semaphore>,
    read: Arc<Semaphore>,
    write: Arc<Semaphore>,
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl RateLimiter {
    pub fn new() -> Self {
        let fallback = Arc::new(LocalRateLimitStore::default());
        Self {
            store: fallback.clone(),
            fallback,
            login: Arc::new(Semaphore::new(RequestKind::Login.concurrency())),
            read: Arc::new(Semaphore::new(RequestKind::Read.concurrency())),
            write: Arc::new(Semaphore::new(RequestKind::Write.concurrency())),
        }
    }

    pub fn with_store(mut self, store: Arc<dyn RateLimitStore>) -> Self {
        self.store = store;
        self
    }

    async fn check(&self, client: &str, kind: RequestKind) -> bool {
        let key = format!("jxc:rate_limit:{kind:?}:{client}");
        match self.store.increment(&key, kind.limit()).await {
            Ok(allowed) => allowed,
            Err(error) => {
                tracing::warn!(%error, "rate limit store failed; falling back to local limit");
                self.fallback
                    .increment(&key, kind.limit())
                    .await
                    .unwrap_or(false)
            }
        }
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
    let kind = if matches!(path, "/api/auth/login" | "/auth/login") {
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
    use super::{LocalRateLimitStore, RateLimiter, RequestKind};
    use jxc_application::RateLimitStore;

    #[tokio::test]
    async fn login_limit_is_enforced_per_client_and_kind() {
        let store = LocalRateLimitStore::default();
        for _ in 0..10 {
            assert!(store.increment("login:127.0.0.1", 10).await.unwrap());
        }
        assert!(!store.increment("login:127.0.0.1", 10).await.unwrap());
        assert!(store.increment("login:127.0.0.2", 10).await.unwrap());
        assert!(store.increment("read:127.0.0.1", 10).await.unwrap());

        let limiter = RateLimiter::new();
        assert!(limiter.check("127.0.0.1", RequestKind::Login).await);
    }
}
