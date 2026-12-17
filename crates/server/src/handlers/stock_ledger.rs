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
    pub warehouse_id: Option<String>,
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

pub async fn list_cost_layers_v2(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<StockLedgerQuery>,
) -> Result<Json<ApiResponse<Vec<CostLayerDto>>>, ApiErrorResponse> {
    let warehouse_id = query
        .warehouse_id
        .as_deref()
        .map(parse_uuid)
        .transpose()?
        .ok_or_else(|| {
            ApiErrorResponse::from(jxc_application::AppError::validation("缺少仓库 ID"))
        })?
        .into();
    let sku_id = parse_sku(query.sku_id)?.ok_or_else(|| {
        ApiErrorResponse::from(jxc_application::AppError::validation("缺少 SKU ID"))
    })?;
    ok(state
        .stock_query
        .cost_layers(context.actor, warehouse_id, sku_id)
        .await?)
}

pub async fn list_expired_release_audits(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<StockLedgerQuery>,
) -> Result<Json<ApiResponse<Page<ExpiredReleaseAuditDto>>>, ApiErrorResponse> {
    let warehouse_id = query
        .warehouse_id
        .as_deref()
        .map(parse_uuid)
        .transpose()?
        .map(jxc_domain::WarehouseId::from);
    let limit = query.limit.unwrap_or(50);
    let offset = query.offset.unwrap_or(0);
    let page = state
        .stock_query
        .expired_release_audits(context.actor, warehouse_id, limit, offset)
        .await?;
    ok(Page::new(
        page.items,
        page.total,
        limit.clamp(1, 200),
        offset.max(0),
    ))
}

pub async fn reconcile_stocks_v2(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<StockLedgerQuery>,
) -> Result<Json<ApiResponse<StockReconciliationReportDto>>, ApiErrorResponse> {
    let warehouse_id = query
        .warehouse_id
        .as_deref()
        .map(parse_uuid)
        .transpose()?
        .map(jxc_domain::WarehouseId::from);
    ok(state
        .stock_query
        .reconcile(context.actor, warehouse_id)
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
        .map(|value| parse_uuid(&value).map(jxc_domain::SkuId::from))
        .transpose()
}

fn parse_uuid(value: &str) -> Result<uuid::Uuid, ApiErrorResponse> {
    value
        .parse::<uuid::Uuid>()
        .map_err(|_| ApiErrorResponse::from(jxc_application::AppError::validation("ID 无效")))
}
