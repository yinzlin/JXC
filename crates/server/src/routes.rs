use anyhow::{Context, Result};
use axum::{
    Router,
    routing::{delete, get, post, put},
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
        .route("/auth/password", post(change_password))
        .route("/v2/goods", get(list_goods).post(create_goods))
        .route("/v2/goods/search", get(search_goods))
        .route(
            "/v2/goods/with-default-sku",
            post(create_goods_with_default_sku),
        )
        .route("/v2/goods/{id}", get(get_goods).put(update_goods))
        .route(
            "/v2/goods/{id}/deactivation-impact",
            get(goods_deactivation_impact),
        )
        .route("/v2/goods/{id}/merge-impact", get(goods_merge_impact))
        .route("/v2/goods/{id}/merge", post(merge_goods))
        .route("/v2/master-data-audits", get(list_master_data_audit_logs))
        .route("/v2/skus/scan", post(scan_sku))
        .route("/v2/skus/{id}/legacy-product", get(sku_legacy_product))
        .route(
            "/v2/skus/{id}/legacy-product/ensure",
            post(ensure_legacy_product_for_sku),
        )
        .route("/v2/skus", get(list_skus).post(create_sku))
        .route("/v2/skus/{id}", get(get_sku).put(update_sku))
        .route(
            "/v2/skus/{id}/deactivation-impact",
            get(sku_deactivation_impact),
        )
        .route(
            "/v2/skus/{id}/scale-codes",
            get(list_sku_scale_codes).post(create_sku_scale_code),
        )
        .route(
            "/v2/skus/{id}/scale-codes/{code_id}",
            put(update_sku_scale_code).delete(delete_sku_scale_code),
        )
        .route("/v2/units", get(list_units).post(create_unit))
        .route(
            "/v2/external-mappings",
            get(list_external_mappings).post(bind_external_mapping),
        )
        .route(
            "/v2/external-mappings/source",
            get(find_external_mapping_by_source),
        )
        .route(
            "/v2/external-mappings/{id}",
            get(get_external_mapping).delete(unbind_external_mapping),
        )
        .route(
            "/v2/product-sku-bindings",
            get(list_product_sku_bindings).post(bind_product_sku),
        )
        .route(
            "/v2/product-sku-bindings/ensure-default",
            post(ensure_default_product_sku),
        )
        .route("/products", get(list_products).post(create_product))
        .route(
            "/products/{id}",
            get(get_product).put(update_product).delete(delete_product),
        )
        .route(
            "/products/{id}/units",
            get(list_product_units).post(create_product_unit),
        )
        .route("/products/{id}/units/{unit_id}", put(update_product_unit))
        .route(
            "/products/{id}/barcodes",
            get(list_product_barcodes).post(create_product_barcode),
        )
        .route(
            "/products/{id}/barcodes/{barcode_id}",
            put(update_product_barcode).delete(delete_product_barcode),
        )
        .route("/barcodes/resolve", get(resolve_product_by_barcode))
        .route("/scale/barcodes/parse", post(parse_scale_barcode))
        .route(
            "/scale-devices",
            get(list_scale_devices).post(create_scale_device),
        )
        .route(
            "/scale-devices/{id}",
            put(update_scale_device).delete(delete_scale_device),
        )
        .route(
            "/products/{id}/scale-codes",
            get(list_product_scale_codes).post(create_product_scale_code),
        )
        .route(
            "/products/{id}/scale-codes/{code_id}",
            put(update_product_scale_code).delete(delete_product_scale_code),
        )
        .route("/product-barcodes/export", get(export_product_barcodes))
        .route("/product-barcodes/import", post(import_product_barcodes))
        .route("/products/{id}/display-alias", put(set_display_alias))
        .route(
            "/products/{id}/aliases",
            get(list_aliases).post(create_alias),
        )
        .route(
            "/products/{id}/aliases/{alias_id}",
            put(update_alias).delete(delete_alias),
        )
        .route("/warehouses/{id}/display-alias", put(set_display_alias))
        .route(
            "/warehouses/{id}/aliases",
            get(list_aliases).post(create_alias),
        )
        .route(
            "/warehouses/{id}/aliases/{alias_id}",
            put(update_alias).delete(delete_alias),
        )
        .route("/warehouses", get(list_warehouses).post(create_warehouse))
        .route(
            "/warehouses/{id}",
            get(get_warehouse)
                .put(update_warehouse)
                .delete(delete_warehouse),
        )
        .route("/partners/{id}/display-alias", put(set_display_alias))
        .route(
            "/partners/{id}/aliases",
            get(list_aliases).post(create_alias),
        )
        .route(
            "/partners/{id}/aliases/{alias_id}",
            put(update_alias).delete(delete_alias),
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
            "/purchase-orders/{id}/close-short",
            post(close_purchase_short),
        )
        .route(
            "/sales-orders",
            get(list_sales_orders).post(create_sales_order),
        )
        .route("/sales-orders/{id}", get(get_sales_order))
        .route("/sales-orders/{id}/submit", post(submit_sales_order))
        .route("/sales-orders/{id}/cancel", post(cancel_sales_order))
        .route("/sales-orders/{id}/ship", post(ship_sales_order))
        .route(
            "/product-categories",
            get(list_categories).post(create_category),
        )
        .route("/product-categories/reorder", post(reorder_category))
        .route(
            "/product-categories/{id}",
            put(update_category).delete(delete_category),
        )
        .route(
            "/partner-categories",
            get(list_categories).post(create_category),
        )
        .route("/partner-categories/reorder", post(reorder_category))
        .route(
            "/partner-categories/{id}",
            put(update_category).delete(delete_category),
        )
        .route(
            "/warehouse-categories",
            get(list_categories).post(create_category),
        )
        .route("/warehouse-categories/reorder", post(reorder_category))
        .route(
            "/warehouse-categories/{id}",
            put(update_category).delete(delete_category),
        )
        .route(
            "/product-partner-links",
            get(list_product_partner_links).post(create_product_partner_link),
        )
        .route(
            "/product-partner-links/{id}",
            put(update_product_partner_link).delete(delete_product_partner_link),
        )
        .route("/inventory/balances", get(list_stock_balances))
        .route("/inventory/movements", get(list_stock_movements))
        .route("/inventory/adjustments", post(adjust_stock))
        .route(
            "/stock-bills",
            get(list_stock_bills).post(create_stock_bill),
        )
        .route("/stock-bills/export", get(export_stock_bills))
        .route("/stock-bills/count-policy", get(get_count_policy))
        .route("/stock-bills/{id}", get(get_stock_bill))
        .route("/stock-bills/{id}/recount", post(recount_stock_bill))
        .route("/stock-bills/{id}/submit", post(submit_stock_bill))
        .route("/stock-bills/{id}/approve", post(approve_stock_bill))
        .route("/stock-bills/{id}/void", post(void_stock_bill))
        .route("/stock-bills/{id}/execute", post(execute_stock_bill))
        .route(
            "/stock-bills/{id}/reverse-execute",
            post(reverse_execute_stock_bill),
        )
        .route(
            "/stock-bills/{id}/receive-transit",
            post(receive_transit_stock_bill),
        )
        .route("/v2/accounting-periods", get(list_accounting_periods))
        .route(
            "/v2/accounting-periods/{period}",
            get(get_accounting_period),
        )
        .route(
            "/v2/accounting-periods/{period}/close",
            post(close_accounting_period),
        )
        .route(
            "/v2/accounting-periods/{period}/reopen",
            post(reopen_accounting_period),
        )
        .route("/v2/expiry-alerts", get(list_expiry_alerts))
        .route("/v2/expiry-alerts/summary", get(expiry_alert_summary))
        .route(
            "/v2/expiry-alerts/read-all",
            post(mark_all_expiry_alerts_read),
        )
        .route("/v2/expiry-alerts/scan", post(scan_expiry_alerts))
        .route(
            "/v2/expiry-alerts/webhook-config",
            get(get_expiry_webhook_config).put(save_expiry_webhook_config),
        )
        .route("/v2/expiry-alerts/{id}/read", post(mark_expiry_alert_read))
        .route("/v2/expiry-alerts/{id}/handle", post(handle_expiry_alert))
        .route("/v2/stocks", get(list_stock_balances_v2))
        .route("/v2/cost-layers", get(list_cost_layers_v2))
        .route("/v2/stocks/reconciliation", get(reconcile_stocks_v2))
        .route("/v2/reconciliation/run", post(run_inspection))
        .route("/v2/reconciliation/runs", get(list_runs))
        .route("/v2/reconciliation/alerts", get(list_alerts))
        .route(
            "/v2/reconciliation/alerts/{id}/resolve",
            post(resolve_alert),
        )
        .route("/v2/stocks/expiring", get(list_expiring_stocks_v2))
        .route(
            "/v2/stocks/expired-release-audits",
            get(list_expired_release_audits),
        )
        .route("/v2/stock-flows", get(list_stock_flows_v2))
        .route(
            "/v2/stock-reservations",
            get(list_stock_reservations).post(create_stock_reservation),
        )
        .route("/v2/stock-reservations/{id}", get(get_stock_reservation))
        .route(
            "/v2/stock-reservations/{id}/events",
            get(list_stock_reservation_events),
        )
        .route(
            "/v2/stock-reservations/{id}/release",
            post(release_stock_reservation),
        )
        .route(
            "/v2/stock-reservations/{id}/consume",
            post(consume_stock_reservation),
        )
        .route(
            "/opening-initialization",
            get(get_opening_initialization).post(initialize_opening),
        )
        .route("/company", get(company).put(save_company))
        .route(
            "/departments",
            get(list_departments).post(create_department),
        )
        .route("/departments/{id}", put(update_department))
        .route("/employees", get(list_employees).post(create_employee))
        .route("/employees/{id}", put(update_employee))
        .route(
            "/unit-groups",
            get(list_unit_groups).post(create_unit_group),
        )
        .route("/unit-groups/{id}", put(update_unit_group))
        .route(
            "/dictionaries",
            get(list_dictionary_entries).post(create_dictionary_entry),
        )
        .route("/dictionaries/{id}", put(update_dictionary_entry))
        .route("/settings", get(list_settings))
        .route("/settings/{key}", put(save_setting))
        .route(
            "/costing-method-changes",
            get(list_changes).post(request_change),
        )
        .route("/costing-method-changes/{id}", get(get_change))
        .route("/costing-method-changes/{id}/decide", post(decide_change))
        .route(
            "/month-end-closings",
            get(list_closings).post(calculate_closing),
        )
        .route("/month-end-closings/{id}", get(get_closing))
        .route("/month-end-closings/{id}/review", post(review_closing))
        .route("/month-end-closings/{id}/lock", post(lock_closing))
        .route("/month-end-closings/{id}/reopen", post(reopen_closing))
        .route("/import-batches", get(list_batches).post(create_batch))
        .route("/import-batches/{id}", get(get_batch))
        .route(
            "/import-batches/{id}/rows",
            get(list_rows).post(append_rows),
        )
        .route("/import-batches/{id}/match", post(run_matching))
        .route("/import-batches/{id}/conflicts", get(list_conflicts))
        .route(
            "/import-batches/{id}/rows/{row_id}/confirm",
            post(confirm_match),
        )
        .route("/import-batches/{id}/verify", post(verify_batch))
        .route("/import-batches/{id}/report", get(batch_report))
        .route("/import-batches/{id}/rollback", post(rollback_batch))
        .route(
            "/attribute-definitions",
            get(list_attribute_definitions).post(create_attribute_definition),
        )
        .route(
            "/attribute-definitions/{id}",
            get(get_attribute_definition).put(update_attribute_definition),
        )
        .route(
            "/goods/{goods_id}/attributes",
            get(list_goods_attribute_values).post(set_goods_attribute_value),
        )
        .route(
            "/serial-numbers",
            get(list_serial_numbers).post(register_serial_numbers),
        )
        .route("/serial-numbers/issue", post(issue_serial_numbers))
        .route("/serial-numbers/return", post(return_serial_numbers))
        .route("/boms", get(list_boms).post(create_bom))
        .route(
            "/boms/{id}",
            get(get_bom).put(update_bom).delete(delete_bom),
        )
        .route("/boms/{id}/items", get(list_bom_items).post(add_bom_item))
        .route("/boms/{id}/items/{item_id}", delete(delete_bom_item))
        .route(
            "/price-lists",
            get(list_price_lists).post(create_price_list),
        )
        .route("/price-lists/resolve", post(resolve_price))
        .route(
            "/price-lists/{id}",
            get(get_price_list)
                .put(update_price_list)
                .delete(delete_price_list),
        )
        .route(
            "/price-lists/{id}/items",
            get(list_price_list_items).post(add_price_list_item),
        )
        .route(
            "/price-lists/{id}/items/{item_id}",
            delete(delete_price_list_item),
        )
        .route(
            "/price-strategies",
            get(list_price_strategies).post(create_price_strategy),
        )
        .route(
            "/price-strategies/{id}",
            put(update_price_strategy).delete(delete_price_strategy),
        )
        .route("/sku-sequence", get(sku_sequence))
        .route("/foundation/food-extension", get(food_extension_state))
        .route(
            "/foundation/food-extension/products/{product_id}",
            put(save_food_product_profile),
        )
        .route("/foundation/options", get(foundation_options));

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
        .layer(axum::extract::DefaultBodyLimit::max(8 * 1024 * 1024))
        .layer(axum::middleware::from_fn(request_context_middleware))
        .layer(ConcurrencyLimitLayer::new(256))
        .layer(TimeoutLayer::with_status_code(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            std::time::Duration::from_secs(15),
        ))
        .layer(TraceLayer::new_for_http())
        .layer(cors))
}
