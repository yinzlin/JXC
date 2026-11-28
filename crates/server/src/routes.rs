use anyhow::{Context, Result};
use axum::{
    Router,
    routing::{get, post},
};
use tower::limit::ConcurrencyLimitLayer;
use tower_http::{
    cors::{AllowOrigin, CorsLayer},
    timeout::TimeoutLayer,
    trace::TraceLayer,
};

use crate::{
    auth::{auth_middleware, health_live, health_ready, request_context_middleware},
    handlers::*,
    rate_limit::rate_limit_middleware,
    state::AppState,
};

pub fn router(state: AppState, frontend_origin: &str) -> Result<Router> {
    let origin = frontend_origin
        .parse::<axum::http::HeaderValue>()
        .context("FRONTEND_ORIGIN 必须是合法的 HTTP Origin")?;
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list([origin]))
        .allow_headers(vec![
            axum::http::HeaderName::from_static("content-type"),
            axum::http::HeaderName::from_static("idempotency-key"),
            axum::http::HeaderName::from_static("x-request-id"),
        ])
        .allow_methods(vec![
            axum::http::Method::GET,
            axum::http::Method::POST,
            axum::http::Method::PUT,
            axum::http::Method::DELETE,
        ])
        .allow_credentials(true);

    let api = Router::new()
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/auth/me", get(me))
        .route("/auth/permissions", get(permissions))
        .route("/products", get(list_products).post(create_product))
        .route(
            "/products/{id}",
            get(get_product).put(update_product).delete(delete_product),
        )
        .route("/warehouses", get(list_warehouses).post(create_warehouse))
        .route(
            "/warehouses/{id}",
            get(get_warehouse)
                .put(update_warehouse)
                .delete(delete_warehouse),
        )
        .route("/partners", get(list_partners).post(create_partner))
        .route(
            "/partners/{id}",
            get(get_partner).put(update_partner).delete(delete_partner),
        )
        .route(
            "/purchase-orders",
            get(list_purchase_orders).post(create_purchase_order),
        )
        .route("/purchase-orders/{id}", get(get_purchase_order))
        .route("/purchase-orders/{id}/submit", post(submit_purchase_order))
        .route("/purchase-orders/{id}/cancel", post(cancel_purchase_order))
        .route(
            "/purchase-orders/{id}/receive",
            post(receive_purchase_order),
        )
        .route(
            "/sales-orders",
            get(list_sales_orders).post(create_sales_order),
        )
        .route("/sales-orders/{id}", get(get_sales_order))
        .route("/sales-orders/{id}/submit", post(submit_sales_order))
        .route("/sales-orders/{id}/cancel", post(cancel_sales_order))
        .route("/sales-orders/{id}/ship", post(ship_sales_order))
        .route("/inventory/balances", get(list_stock_balances))
        .route("/inventory/movements", get(list_stock_movements))
        .route("/inventory/adjustments", post(adjust_stock));

    let api = api
        .with_state(state.clone())
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth_middleware,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            rate_limit_middleware,
        ));

    Ok(Router::new()
        .route("/health/live", get(health_live))
        .route("/health/ready", get(health_ready))
        .nest("/api", api)
        .with_state(state)
        .layer(axum::middleware::from_fn(request_context_middleware))
        .layer(ConcurrencyLimitLayer::new(256))
        .layer(TimeoutLayer::with_status_code(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            std::time::Duration::from_secs(15),
        ))
        .layer(TraceLayer::new_for_http())
        .layer(cors))
}
