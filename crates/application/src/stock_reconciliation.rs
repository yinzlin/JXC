use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use jxc_contracts::{
    StockReconciliationIssueDto, StockReconciliationIssueKind, StockReconciliationReportDto,
};

pub const RECONCILIATION_ISSUE_LIMIT: usize = 200;

#[derive(Debug, Clone)]
pub struct ReconciliationStock {
    pub stock_id: uuid::Uuid,
    pub warehouse_id: uuid::Uuid,
    pub sku_id: uuid::Uuid,
    pub sku_code: String,
    pub sku_name: String,
    pub batch_no: String,
    pub quantity_raw: i64,
    pub amount_raw: i64,
}

#[derive(Debug, Clone)]
pub struct ReconciliationFlow {
    pub flow_id: uuid::Uuid,
    pub warehouse_id: uuid::Uuid,
    pub sku_id: uuid::Uuid,
    pub sku_code: String,
    pub sku_name: String,
    pub batch_no: String,
    pub direction: String,
    pub quantity_raw: i64,
    pub quantity_after_raw: i64,
    pub occurred_at: DateTime<Utc>,
    pub reference_type: String,
    pub reference_id: String,
}

#[derive(Debug, Clone)]
pub struct ReconciliationCostFlow {
    pub warehouse_id: uuid::Uuid,
    pub sku_id: uuid::Uuid,
    pub batch_no: String,
    pub direction: String,
    pub amount_raw: i64,
}

#[derive(Debug, Default)]
struct BatchTotals {
    quantity: i128,
    last_flow: Option<(uuid::Uuid, DateTime<Utc>, String, String)>,
}

pub fn build_reconciliation_report(
    stocks: Vec<ReconciliationStock>,
    flows: Vec<ReconciliationFlow>,
    cost_flows: Vec<ReconciliationCostFlow>,
    scanned_at: DateTime<Utc>,
) -> StockReconciliationReportDto {
    let mut quantities = BTreeMap::<(uuid::Uuid, uuid::Uuid, String), BatchTotals>::new();
    let mut amounts = BTreeMap::<(uuid::Uuid, uuid::Uuid, String), i128>::new();
    for flow in &flows {
        let key = (flow.warehouse_id, flow.sku_id, flow.batch_no.clone());
        let total = quantities.entry(key).or_default();
        let sign = if flow.direction == "in" { 1 } else { -1 };
        total.quantity += i128::from(flow.quantity_raw) * sign;
        total.last_flow = Some((
            flow.flow_id,
            flow.occurred_at,
            flow.reference_type.clone(),
            flow.reference_id.clone(),
        ));
    }
    for flow in &cost_flows {
        let key = (flow.warehouse_id, flow.sku_id, flow.batch_no.clone());
        let sign = match flow.direction.as_str() {
            "in" => 1,
            "out" => -1,
            // `adjust` carries a signed amount for cost-only adjustments.
            "adjust" => 1,
            _ => 0,
        };
        *amounts.entry(key).or_default() += i128::from(flow.amount_raw) * sign;
    }

    let mut issues = Vec::<StockReconciliationIssueDto>::new();
    let mut quantity_issues = 0_i64;
    let mut cost_issues = 0_i64;
    let mut flow_balance_issues = 0_i64;
    let mut orphan_flow_issues = 0_i64;

    for stock in &stocks {
        let key = (stock.warehouse_id, stock.sku_id, stock.batch_no.clone());
        let flow_total = quantities.get(&key);
        let expected_quantity = flow_total.map_or(0, |total| total.quantity);
        if i128::from(stock.quantity_raw) != expected_quantity {
            quantity_issues += 1;
            issues.push(issue(
                StockReconciliationIssueKind::QuantityMismatch,
                Some(stock),
                flow_total.and_then(|total| total.last_flow.as_ref()),
                fixed4(expected_quantity),
                fixed4(i128::from(stock.quantity_raw)),
                fixed4(i128::from(stock.quantity_raw) - expected_quantity),
                "库存当前数量与不可变数量流水净额不一致",
            ));
        }

        // Cost flows may legitimately be absent only when quantity is zero and
        // amount is zero; any nonzero balance still requires an explanation.
        let expected_amount = amounts.get(&key).copied().unwrap_or(0);
        if i128::from(stock.amount_raw) != expected_amount {
            cost_issues += 1;
            issues.push(issue(
                StockReconciliationIssueKind::CostMismatch,
                Some(stock),
                flow_total.and_then(|total| total.last_flow.as_ref()),
                fixed4(expected_amount),
                fixed4(i128::from(stock.amount_raw)),
                fixed4(i128::from(stock.amount_raw) - expected_amount),
                "库存金额与成本流水净额（含反向流水）不一致",
            ));
        }
    }

    let stock_keys: std::collections::BTreeSet<_> = stocks
        .iter()
        .map(|stock| (stock.warehouse_id, stock.sku_id, stock.batch_no.clone()))
        .collect();
    for flow in &flows {
        let key = (flow.warehouse_id, flow.sku_id, flow.batch_no.clone());
        if !stock_keys.contains(&key) {
            // A zero-quantity stock row is normally retained, so a missing key
            // indicates a broken stock/flow relation rather than a normal zero
            // balance. Report once per flow to preserve precise traceability.
            orphan_flow_issues += 1;
            issues.push(issue_from_flow(
                StockReconciliationIssueKind::OrphanFlow,
                flow,
                "存在对应库存行",
                "库存行缺失",
                fixed4(i128::from(flow.quantity_raw)),
                "数量流水找不到同仓库/SKU/批次的库存行",
            ));
        }
    }

    // Check running `qty_after` in stable occurrence order. The flow list is
    // sorted by batch and occurred_at/id by the database adapters.
    let mut running = BTreeMap::<(uuid::Uuid, uuid::Uuid, String), i128>::new();
    let mut previous_flow = BTreeMap::<(uuid::Uuid, uuid::Uuid, String), uuid::Uuid>::new();
    for flow in &flows {
        let key = (flow.warehouse_id, flow.sku_id, flow.batch_no.clone());
        let sign = if flow.direction == "in" { 1 } else { -1 };
        let next = running.entry(key.clone()).or_default();
        *next += i128::from(flow.quantity_raw) * sign;
        if *next != i128::from(flow.quantity_after_raw) {
            flow_balance_issues += 1;
            let stock = stocks
                .iter()
                .find(|stock| {
                    stock.warehouse_id == flow.warehouse_id
                        && stock.sku_id == flow.sku_id
                        && stock.batch_no == flow.batch_no
                })
                .cloned();
            issues.push(issue(
                StockReconciliationIssueKind::FlowBalanceMismatch,
                stock.as_ref(),
                Some(&(
                    flow.flow_id,
                    flow.occurred_at,
                    flow.reference_type.clone(),
                    flow.reference_id.clone(),
                )),
                fixed4(*next),
                fixed4(i128::from(flow.quantity_after_raw)),
                fixed4(i128::from(flow.quantity_after_raw) - *next),
                format!(
                    "流水 qty_after 与按 occurred_at/id 重算的余额不一致（上一笔 {:?}）",
                    previous_flow.get(&key)
                ),
            ));
        }
        previous_flow.insert(key, flow.flow_id);
    }

    let issues_total = issues.len() as i64;
    let truncated = issues.len() > RECONCILIATION_ISSUE_LIMIT;
    let issues = issues
        .into_iter()
        .take(RECONCILIATION_ISSUE_LIMIT)
        .collect();
    StockReconciliationReportDto {
        balanced: issues_total == 0,
        stocks_scanned: stocks.len() as i64,
        flows_scanned: flows.len() as i64,
        cost_flows_scanned: cost_flows.len() as i64,
        issues_total,
        quantity_issues,
        cost_issues,
        flow_balance_issues,
        orphan_flow_issues,
        issues,
        truncated,
        scanned_at,
    }
}

#[allow(clippy::too_many_arguments)]
fn issue(
    kind: StockReconciliationIssueKind,
    stock: Option<&ReconciliationStock>,
    flow: Option<&(uuid::Uuid, DateTime<Utc>, String, String)>,
    expected: String,
    actual: String,
    difference: String,
    message: impl Into<String>,
) -> StockReconciliationIssueDto {
    let stock = stock.expect("stock-backed issue requires a stock row");
    let (warehouse_id, sku_id, sku_code, sku_name, batch_no, stock_id) = (
        stock.warehouse_id,
        stock.sku_id,
        stock.sku_code.clone(),
        stock.sku_name.clone(),
        stock.batch_no.clone(),
        Some(stock.stock_id),
    );
    StockReconciliationIssueDto {
        kind: kind.as_str().into(),
        warehouse_id,
        sku_id,
        sku_code,
        sku_name,
        batch_no,
        stock_id,
        flow_id: flow.map(|value| value.0),
        occurred_at: flow.map(|value| value.1),
        reference_type: flow.map(|value| value.2.clone()),
        reference_id: flow.map(|value| value.3.clone()),
        expected,
        actual,
        difference,
        message: message.into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn issue_from_flow(
    kind: StockReconciliationIssueKind,
    flow: &ReconciliationFlow,
    expected: impl Into<String>,
    actual: impl Into<String>,
    difference: String,
    message: impl Into<String>,
) -> StockReconciliationIssueDto {
    StockReconciliationIssueDto {
        kind: kind.as_str().into(),
        warehouse_id: flow.warehouse_id,
        sku_id: flow.sku_id,
        sku_code: flow.sku_code.clone(),
        sku_name: flow.sku_name.clone(),
        batch_no: flow.batch_no.clone(),
        stock_id: None,
        flow_id: Some(flow.flow_id),
        occurred_at: Some(flow.occurred_at),
        reference_type: Some(flow.reference_type.clone()),
        reference_id: Some(flow.reference_id.clone()),
        expected: expected.into(),
        actual: actual.into(),
        difference,
        message: message.into(),
    }
}

fn fixed4(value: i128) -> String {
    let negative = value < 0;
    let digits = value.unsigned_abs();
    let whole = digits / 10_000;
    let fraction = digits % 10_000;
    format!("{}{whole}.{fraction:04}", if negative { "-" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stock(warehouse: uuid::Uuid, sku: uuid::Uuid, qty: i64, amount: i64) -> ReconciliationStock {
        ReconciliationStock {
            stock_id: uuid::Uuid::now_v7(),
            warehouse_id: warehouse,
            sku_id: sku,
            sku_code: "SKU-1".into(),
            sku_name: "测试商品".into(),
            batch_no: "B1".into(),
            quantity_raw: qty,
            amount_raw: amount,
        }
    }

    #[test]
    fn balanced_ledger_reports_no_issues_with_fixed4_values() {
        let warehouse = uuid::Uuid::now_v7();
        let sku = uuid::Uuid::now_v7();
        let now = Utc::now();
        let flows = vec![
            ReconciliationFlow {
                flow_id: uuid::Uuid::now_v7(),
                warehouse_id: warehouse,
                sku_id: sku,
                sku_code: "SKU-1".into(),
                sku_name: "测试商品".into(),
                batch_no: "B1".into(),
                direction: "in".into(),
                quantity_raw: 100_000,
                quantity_after_raw: 100_000,
                occurred_at: now,
                reference_type: "purchase".into(),
                reference_id: "in-1".into(),
            },
            ReconciliationFlow {
                flow_id: uuid::Uuid::now_v7(),
                warehouse_id: warehouse,
                sku_id: sku,
                sku_code: "SKU-1".into(),
                sku_name: "测试商品".into(),
                batch_no: "B1".into(),
                direction: "out".into(),
                quantity_raw: 40_000,
                quantity_after_raw: 60_000,
                occurred_at: now + chrono::Duration::seconds(1),
                reference_type: "sale".into(),
                reference_id: "out-1".into(),
            },
        ];
        let costs = vec![
            ReconciliationCostFlow {
                warehouse_id: warehouse,
                sku_id: sku,
                batch_no: "B1".into(),
                direction: "in".into(),
                amount_raw: 500_000,
            },
            ReconciliationCostFlow {
                warehouse_id: warehouse,
                sku_id: sku,
                batch_no: "B1".into(),
                direction: "out".into(),
                amount_raw: 300_000,
            },
        ];
        let report = build_reconciliation_report(
            vec![stock(warehouse, sku, 60_000, 200_000)],
            flows,
            costs,
            now,
        );
        assert!(report.balanced);
        assert_eq!(report.issues_total, 0);
        assert_eq!(report.stocks_scanned, 1);
        assert_eq!(report.flows_scanned, 2);
        assert_eq!(report.cost_flows_scanned, 2);
    }

    #[test]
    fn injected_quantity_cost_and_running_balance_differences_are_located() {
        let warehouse = uuid::Uuid::now_v7();
        let sku = uuid::Uuid::now_v7();
        let now = Utc::now();
        let mut first = ReconciliationFlow {
            flow_id: uuid::Uuid::now_v7(),
            warehouse_id: warehouse,
            sku_id: sku,
            sku_code: "SKU-1".into(),
            sku_name: "测试商品".into(),
            batch_no: "B1".into(),
            direction: "in".into(),
            quantity_raw: 100_000,
            quantity_after_raw: 100_000,
            occurred_at: now,
            reference_type: "purchase".into(),
            reference_id: "in-1".into(),
        };
        // Corrupt only the running balance, not the append-only net quantity.
        first.quantity_after_raw = 90_000;
        let report = build_reconciliation_report(
            vec![stock(warehouse, sku, 110_000, 220_001)],
            vec![first.clone()],
            vec![ReconciliationCostFlow {
                warehouse_id: warehouse,
                sku_id: sku,
                batch_no: "B1".into(),
                direction: "in".into(),
                amount_raw: 200_000,
            }],
            now,
        );
        assert!(!report.balanced);
        assert_eq!(report.quantity_issues, 1);
        assert_eq!(report.cost_issues, 1);
        assert_eq!(report.flow_balance_issues, 1);
        assert_eq!(report.issues_total, 3);
        assert_eq!(report.issues[0].difference, "1.0000");
        assert_eq!(report.issues[1].difference, "2.0001");
        assert_eq!(report.issues[2].expected, "10.0000");
        assert_eq!(report.issues[2].actual, "9.0000");
        assert_eq!(report.issues[2].flow_id, Some(first.flow_id));
        assert_eq!(report.issues[2].reference_id.as_deref(), Some("in-1"));
        assert_eq!(report.issues[2].warehouse_id, warehouse);
    }

    #[test]
    fn orphan_flow_keeps_location_and_counts_independently() {
        let warehouse = uuid::Uuid::now_v7();
        let sku = uuid::Uuid::now_v7();
        let now = Utc::now();
        let flow = ReconciliationFlow {
            flow_id: uuid::Uuid::now_v7(),
            warehouse_id: warehouse,
            sku_id: sku,
            sku_code: "SKU-X".into(),
            sku_name: "孤儿商品".into(),
            batch_no: "OLD".into(),
            direction: "in".into(),
            quantity_raw: 1,
            quantity_after_raw: 1,
            occurred_at: now,
            reference_type: "legacy".into(),
            reference_id: "missing-stock".into(),
        };
        let report = build_reconciliation_report(vec![], vec![flow], vec![], now);
        assert_eq!(report.orphan_flow_issues, 1);
        assert_eq!(report.issues_total, 1);
        assert_eq!(report.issues[0].warehouse_id, warehouse);
        assert_eq!(report.issues[0].sku_code, "SKU-X");
        assert_eq!(report.issues[0].batch_no, "OLD");
    }
}
