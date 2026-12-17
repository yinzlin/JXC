use axum::{
    Json,
    extract::{Extension, Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use jxc_contracts::*;
use jxc_domain::StockBillId;

use crate::{
    auth::AuthContext,
    error::ApiErrorResponse,
    handlers::{IdempotencyKey, ok},
    state::AppState,
};

pub async fn create_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<CreateStockBillRequest>,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let dto = state
        .stock_bills
        .create(context.actor, request, &key)
        .await?;
    ok(dto)
}

pub async fn get_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state.stock_bills.get(context.actor, id).await?)
}

pub async fn submit_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state.stock_bills.submit(context.actor, id, &key).await?)
}

pub async fn approve_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state.stock_bills.approve(context.actor, id, &key).await?)
}

pub async fn void_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state.stock_bills.void(context.actor, id, &key).await?)
}

pub async fn execute_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<ExecuteStockBillRequest>,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state
        .stock_bills
        .execute(context.actor, id, request, &key)
        .await?)
}

pub async fn reverse_execute_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state
        .stock_bills
        .reverse_execute(context.actor, id, &key)
        .await?)
}

pub async fn receive_transit_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
    IdempotencyKey(key): IdempotencyKey,
    Json(request): Json<ReceiveTransitRequest>,
) -> Result<Json<ApiResponse<StockBillDto>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state
        .stock_bills
        .receive(context.actor, id, request, &key)
        .await?)
}

pub async fn recount_stock_bill(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<RecountStockBillResponse>>, ApiErrorResponse> {
    let id = parse_id(&id)?;
    ok(state.stock_bills.recount(context.actor, id).await?)
}

pub async fn get_count_policy(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<ApiResponse<CountPolicyDto>>, ApiErrorResponse> {
    ok(state.stock_bills.count_policy(context.actor).await?)
}

pub async fn list_stock_bills(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<StockBillListQuery>,
) -> Result<Json<ApiResponse<Page<StockBillListItemDto>>>, ApiErrorResponse> {
    ok(state.stock_bills.list(context.actor, query, true).await?)
}

pub async fn export_stock_bills(
    State(state): State<AppState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<StockBillListQuery>,
) -> Result<Response, ApiErrorResponse> {
    let page = state.stock_bills.list(context.actor, query, false).await?;
    let mut csv = String::from(
        "\u{feff}单据号,单据类型,状态,仓库ID,目标仓库ID,来源单号,来源订单ID,明细行数,金额合计,成本合计,版本,创建时间,更新时间\n",
    );
    for item in &page.items {
        let row = [
            item.bill_no.as_str(),
            item.bill_type.as_str(),
            item.status.as_str(),
        ];
        push_csv_row(&mut csv, &row);
        csv.push(',');
        csv.push_str(&csv_field(&item.warehouse_id.map(|id| id.to_string())));
        csv.push(',');
        csv.push_str(&csv_field(
            &item.target_warehouse_id.map(|id| id.to_string()),
        ));
        csv.push(',');
        csv.push_str(&csv_field(&item.source_doc_no));
        csv.push(',');
        csv.push_str(&csv_field(&item.legacy_order_id.map(|id| id.to_string())));
        csv.push_str(&format!(
            ",{},{},{},{},{},{}\n",
            item.detail_count,
            csv_number(&item.total_amount),
            csv_number(&item.total_cost_amount),
            item.version,
            item.created_at.to_rfc3339(),
            item.updated_at.to_rfc3339()
        ));
    }
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"stock-bills.csv\"",
            ),
        ],
        csv,
    )
        .into_response())
}

fn csv_field(value: &Option<String>) -> String {
    match value {
        Some(value) => csv_escape(value),
        None => String::new(),
    }
}

fn csv_number(value: &str) -> String {
    // Fixed-point decimals never start with a formula sigil, but guard anyway
    // so a corrupted cell cannot be interpreted as a spreadsheet formula.
    if value.starts_with(['=', '+', '-', '@']) {
        format!("'{value}")
    } else {
        value.to_string()
    }
}

fn push_csv_row(csv: &mut String, fields: &[&str]) {
    let mut first = true;
    for field in fields {
        if !first {
            csv.push(',');
        }
        first = false;
        csv.push_str(&csv_escape(field));
    }
}

fn csv_escape(value: &str) -> String {
    let needs_quotes = value.contains([',', '"', '\n', '\r']);
    let guarded = if value.starts_with(['=', '+', '-', '@']) {
        format!("'{value}")
    } else {
        value.to_string()
    };
    if needs_quotes {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

fn parse_id(value: &str) -> Result<StockBillId, ApiErrorResponse> {
    value
        .parse::<uuid::Uuid>()
        .map(StockBillId::from)
        .map_err(|_| ApiErrorResponse::from(jxc_application::AppError::validation("单据 ID 无效")))
}
