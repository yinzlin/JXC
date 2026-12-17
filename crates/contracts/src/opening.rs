use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use jxc_domain::OpeningBalanceKind;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OpeningStockLineRequest {
    pub warehouse_id: Uuid,
    pub product_id: Uuid,
    /// 指定库存 SKU；省略时使用商品的绑定 SKU。
    #[serde(default)]
    pub sku_id: Option<Uuid>,
    /// v2 批次号；省略表示无批次。
    #[serde(default)]
    pub batch_no: Option<String>,
    /// v2 效期；省略表示无有效期。
    #[serde(default)]
    pub expire_date: Option<NaiveDate>,
    /// 商品基准单位数量。
    pub quantity: Decimal,
    /// 按商品基准单位填写的成本单价。
    pub unit_cost: Decimal,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OpeningBalanceLineRequest {
    pub kind: OpeningBalanceKind,
    pub partner_id: Uuid,
    pub amount: Decimal,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InitializeOpeningRequest {
    pub initialization_date: NaiveDate,
    #[serde(default)]
    pub stock_lines: Vec<OpeningStockLineRequest>,
    #[serde(default)]
    pub balance_lines: Vec<OpeningBalanceLineRequest>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OpeningStockLineDto {
    pub id: Uuid,
    pub warehouse_id: Uuid,
    pub product_id: Uuid,
    pub sku_id: Option<Uuid>,
    pub batch_no: String,
    pub expire_date: Option<NaiveDate>,
    pub quantity: Decimal,
    pub unit_cost: Decimal,
    pub total_cost: Decimal,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OpeningBalanceLineDto {
    pub id: Uuid,
    pub kind: OpeningBalanceKind,
    pub partner_id: Uuid,
    pub amount: Decimal,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OpeningInitializationDto {
    pub id: Uuid,
    pub initialization_date: NaiveDate,
    pub note: Option<String>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub stock_lines: Vec<OpeningStockLineDto>,
    pub balance_lines: Vec<OpeningBalanceLineDto>,
    pub total_stock_cost: Decimal,
}

impl From<jxc_domain::OpeningInitialization> for OpeningInitializationDto {
    fn from(value: jxc_domain::OpeningInitialization) -> Self {
        let total_stock_cost = value
            .stock_lines
            .iter()
            .filter_map(|line| line.total_cost().ok())
            .sum();
        Self {
            id: value.id.as_uuid(),
            initialization_date: value.initialization_date,
            note: value.note,
            created_by: value.created_by.as_uuid(),
            created_at: value.created_at,
            stock_lines: value
                .stock_lines
                .into_iter()
                .map(|line| {
                    let total_cost = line.total_cost().unwrap_or_default();
                    OpeningStockLineDto {
                        id: line.id,
                        warehouse_id: line.warehouse_id.as_uuid(),
                        product_id: line.product_id.as_uuid(),
                        sku_id: line.sku_id.map(|id| id.as_uuid()),
                        batch_no: line.batch_no,
                        expire_date: line.expire_date,
                        total_cost,
                        quantity: line.quantity,
                        unit_cost: line.unit_cost,
                        note: line.note,
                    }
                })
                .collect(),
            balance_lines: value
                .balance_lines
                .into_iter()
                .map(|line| OpeningBalanceLineDto {
                    id: line.id.as_uuid(),
                    kind: line.kind,
                    partner_id: line.partner_id.as_uuid(),
                    amount: line.amount,
                    note: line.note,
                })
                .collect(),
            total_stock_cost,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_request_accepts_omitted_line_lists() {
        let request: InitializeOpeningRequest = serde_json::from_value(serde_json::json!({
            "initialization_date": "2026-01-01",
            "note": null
        }))
        .unwrap();
        assert!(request.stock_lines.is_empty());
        assert!(request.balance_lines.is_empty());
        assert_eq!(
            request.initialization_date,
            NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()
        );
        assert_eq!(request.note, None);
    }
}
