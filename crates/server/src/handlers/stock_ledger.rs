use axum::{
    Json,
    extract::{Extension, Query, State},
};
use jxc_contracts::*;
use serde::Deserialize;

use crate::{auth::AuthContext, error::ApiErrorResponse, handlers::ok, state::AppState};

#[derive(Debug, Deserialize)]
pub struct StockLedgerQuery {
    pub sku_id: Option<String>,
    pub days: Option<i64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub async fn list_stock_balances_v2(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<StockLedgerQuery>,
) -> Result<Json<ApiResponse<Vec<StockBalanceV2Dto>>>, ApiErrorResponse> {
    let sku_id = parse_sku(query.sku_id)?;
    ok(state
        .stock_query
        .balances(
            context.actor,
            sku_id,
            query.limit.unwrap_or(50),
            query.offset.unwrap_or(0),
        )
        .await?)
}

pub async fn list_stock_flows_v2(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<StockLedgerQuery>,
) -> Result<Json<ApiResponse<Vec<StockFlowV2Dto>>>, ApiErrorResponse> {
    let sku_id = parse_sku(query.sku_id)?;
    ok(state
        .stock_query
        .flows(
            context.actor,
            sku_id,
            query.limit.unwrap_or(50),
            query.offset.unwrap_or(0),
        )
        .await?)
}

pub async fn list_expiring_stocks_v2(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<StockLedgerQuery>,
) -> Result<Json<ApiResponse<Vec<ExpiringStockV2Dto>>>, ApiErrorResponse> {
    ok(state
        .stock_query
        .expiring(
            context.actor,
            query.days.unwrap_or(30),
            query.limit.unwrap_or(100),
            query.offset.unwrap_or(0),
        )
        .await?)
}

fn parse_sku(value: Option<String>) -> Result<Option<jxc_domain::SkuId>, ApiErrorResponse> {
    value
        .map(|value| {
            value
                .parse::<uuid::Uuid>()
                .map(jxc_domain::SkuId::from)
                .map_err(|_| {
                    ApiErrorResponse::from(jxc_application::AppError::validation("SKU ID 无效"))
                })
        })
        .transpose()
}
