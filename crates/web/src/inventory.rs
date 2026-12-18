use dioxus::prelude::*;
use jxc_contracts::*;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::{api::ApiClient, layout::Pagination};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InventoryTab {
    Balances,
    Movements,
    Expiring,
    Reconciliation,
    ReleaseAudits,
}

#[component]
pub fn InventoryPage(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let mut tab = use_signal(|| InventoryTab::Balances);
    let mut revision = use_signal(|| 0_u64);
    let mut balances = use_signal(Vec::<StockBalanceV2Dto>::new);
    let mut movements = use_signal(Vec::<StockMovementDto>::new);
    let mut expiring = use_signal(Vec::<ExpiringStockV2Dto>::new);
    let mut release_audits = use_signal(Vec::<ExpiredReleaseAuditDto>::new);
    let mut reconciliation = use_signal(|| None::<StockReconciliationReportDto>);
    let mut audit_total = use_signal(|| 0_i64);
    let mut audit_warehouse = use_signal(String::new);
    let mut skus = use_signal(Vec::<SkuDto>::new);
    let mut products = use_signal(Vec::<ProductDto>::new);
    let mut warehouses = use_signal(Vec::<WarehouseDto>::new);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut show_adjust = use_signal(|| false);
    let tz_offset = use_context::<Signal<i64>>();
    let mut offset = use_signal(|| 0_i64);
    let mut balance_total = use_signal(|| 0_i64);
    let mut movement_total = use_signal(|| 0_i64);

    use_effect(move || {
        let _ = revision();
        let _ = tab();
        let offset = offset();
        let active_tab = tab();
        let audit_warehouse_id = if active_tab == InventoryTab::ReleaseAudits {
            let value = audit_warehouse();
            if value.is_empty() {
                None
            } else {
                Uuid::parse_str(&value).ok()
            }
        } else {
            None
        };
        loading.set(true);
        error.set(None);
        spawn(async move {
            let api = ApiClient::new();
            if let Err(message) =
                api.stock_balances_v2_page(20, offset)
                    .await
                    .map(|(items, total)| {
                        balance_total.set(total);
                        balances.set(items)
                    })
            {
                error.set(Some(message));
                loading.set(false);
                return;
            }
            if let Err(message) = api.movements_page(20, offset).await.map(|page| {
                movement_total.set(page.total);
                movements.set(page.items)
            }) {
                error.set(Some(message));
            }
            if let Ok(page) = api.products("").await {
                products.set(page.items);
            }
            if let Ok(page) = api.warehouses("").await {
                warehouses.set(page.items);
            }
            if let Ok(items) = api.skus().await {
                skus.set(items);
            }
            if active_tab == InventoryTab::Expiring
                && let Ok(items) = api.expiring_stocks(30).await
            {
                expiring.set(items);
            }
            if active_tab == InventoryTab::Reconciliation {
                match api.reconcile_stocks(None).await {
                    Ok(report) => reconciliation.set(Some(report)),
                    Err(message) => error.set(Some(message)),
                }
            }
            if active_tab == InventoryTab::ReleaseAudits {
                match api
                    .expired_release_audits(audit_warehouse_id, 20, offset)
                    .await
                {
                    Ok(page) => {
                        audit_total.set(page.total);
                        release_audits.set(page.items);
                    }
                    Err(message) => error.set(Some(message)),
                }
            }
            loading.set(false);
        });
    });

    rsx! {
        div { class: "panel-header",
            div {
                h3 { "库存余额与台账" }
                span { class: "muted", "余额读取 v2 库存台账快照，台账按时间倒序分页" }
            }
            if user.can_manage_inventory() {
                button { class: "primary", onclick: move |_| show_adjust.set(true), "库存调整" }
            }
        }
        if show_adjust() {
            AdjustForm {
                products: products(),
                warehouses: warehouses(),
                on_saved: move |_| {
                    show_adjust.set(false);
                    revision.set(revision() + 1);
                    on_notice.call("库存调整成功，台账已记录".into());
                },
            }
        }
        div { class: "tabs",
            button { class: if tab() == InventoryTab::Balances { "active" } else { "" }, onclick: move |_| { tab.set(InventoryTab::Balances); offset.set(0); }, "库存余额" }
            button { class: if tab() == InventoryTab::Movements { "active" } else { "" }, onclick: move |_| { tab.set(InventoryTab::Movements); offset.set(0); }, "库存台账" }
            button { class: if tab() == InventoryTab::Expiring { "active" } else { "" }, onclick: move |_| { tab.set(InventoryTab::Expiring); offset.set(0); }, "效期预警" }
            button { class: if tab() == InventoryTab::Reconciliation { "active" } else { "" }, onclick: move |_| { tab.set(InventoryTab::Reconciliation); offset.set(0); }, "库存对账" }
            button { class: if tab() == InventoryTab::ReleaseAudits { "active" } else { "" }, onclick: move |_| { tab.set(InventoryTab::ReleaseAudits); offset.set(0); }, "放行审计" }
        }
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        if loading() {
            div { class: "panel loading", "正在加载…" }
        } else if tab() == InventoryTab::Balances {
            div { class: "table-wrap",
                table {
                    thead { tr { th { "SKU" } th { "仓库" } th { "批次" } th { "可用库存" } th { "成本金额" } } }
                    tbody {
                        for item in balances() {
                            tr { key: "{item.id}",
                                td { strong { {sku_code(&skus(), item.sku_id)} } }
                                td { {warehouse_name(&warehouses(), item.warehouse_id)} }
                                td { {batch_label(&item.batch_no)} }
                                td { span { class: if item.available_quantity.starts_with('-') { "tag red" } else { "tag green" }, "{item.available_quantity}" } }
                                td { "{item.total_amount}" }
                            }
                        }
                    }
                }
                if balances().is_empty() { div { class: "empty", "暂无库存余额。完成采购入库后会自动生成。" } }
            }
            Pagination { total: balance_total(), offset: offset(), limit: 20, on_change: move |value| offset.set(value) }
        } else if tab() == InventoryTab::Movements {
            div { class: "table-wrap",
                table {
                    thead { tr { th { "时间" } th { "商品" } th { "仓库" } th { "类型" } th { "输入数量及单位 → 基准变动" } th { "变动后" } th { "关联单据" } th { "备注" } } }
                    tbody {
                        for item in movements() {
                            tr { key: "{item.id}",
                                td { {item.created_at.format("%Y-%m-%d %H:%M:%S").to_string()} }
                                td { {product_name(&products(), item.product_id)} }
                                td { {warehouse_name(&warehouses(), item.warehouse_id)} }
                                td { {movement_label(&item.movement_type)} }
                                td { "{item.input_quantity} {item.unit_name_snapshot} × {item.unit_factor} → {movement_quantity(&item)}" }
                                td { "{item.balance_after}" }
                                td { "{item.reference_type} · {crate::app::short_id(Uuid::parse_str(&item.reference_id).unwrap_or_default())}" }
                                td { {item.note.clone().unwrap_or_else(|| "—".into())} }
                            }
                        }
                    }
                }
                if movements().is_empty() { div { class: "empty", "暂无库存流水。" } }
            }
            Pagination { total: movement_total(), offset: offset(), limit: 20, on_change: move |value| offset.set(value) }
        } else if tab() == InventoryTab::Expiring {
            div { class: "table-wrap",
                table {
                    thead { tr { th { "批次号" } th { "SKU" } th { "仓库" } th { "效期" } th { "剩余天数" } th { "账面数量" } th { "可用数量" } } }
                    tbody {
                        for item in expiring() {
                            tr { key: "{item.stock_id}",
                                td { strong { {batch_label(&item.batch_no)} } }
                                td { {sku_code(&skus(), item.sku_id)} }
                                td { {warehouse_name(&warehouses(), item.warehouse_id)} }
                                td { {item.expire_date.format("%Y-%m-%d").to_string()} }
                                td {
                                    if item.days_remaining < 0 {
                                        span { class: "tag red", "已过期 {-item.days_remaining} 天" }
                                    } else if item.days_remaining == 0 {
                                        span { class: "tag red", "今天到期" }
                                    } else if item.days_remaining <= 7 {
                                        span { class: "tag amber", "{item.days_remaining} 天" }
                                    } else {
                                        span { class: "tag", "{item.days_remaining} 天" }
                                    }
                                }
                                td { {item.quantity.clone()} }
                                td { {item.available_quantity.clone()} }
                            }
                        }
                    }
                }
                if expiring().is_empty() { div { class: "empty", "未来 30 天内没有临期或已过期批次。" } }
            }
        } else if tab() == InventoryTab::Reconciliation {
            if let Some(report) = reconciliation() {
                ReconciliationPanel {
                    report,
                    warehouses: warehouses(),
                    on_refresh: move |_| revision.set(revision() + 1),
                }
            } else {
                div { class: "empty", "尚未完成对账。" }
            }
        } else {
            div { class: "toolbar audit-filter",
                label { "仓库范围",
                    select {
                        value: "{audit_warehouse()}",
                        onchange: move |event| {
                            audit_warehouse.set(event.value());
                            offset.set(0);
                        },
                        option { value: "", "全部可读仓库" }
                        for item in warehouses().into_iter().filter(|item| item.active) {
                            option { key: "{item.id}", value: "{item.id}", "{item.name}" }
                        }
                    }
                }
                span { class: "muted", "仅展示成功记账的过期放行；失败请求不会产生审计。" }
            }
            div { class: "table-wrap",
                table {
                    thead { tr { th { "时间" } th { "单据" } th { "环节" } th { "放行原因" } th { "操作人" } th { "源仓 / 目标仓 / 在途仓" } } }
                    tbody {
                        for item in release_audits() {
                            tr { key: "{item.id}",
                                td { {(item.created_at + chrono::Duration::hours(tz_offset())).format("%Y-%m-%d %H:%M:%S").to_string()} }
                                td {
                                    strong { "{item.bill_no}" }
                                    span { class: "muted setting-key-sub", "{stock_bill_type_label(&item.bill_type)}" }
                                }
                                td { {release_stage_label(item.stage.as_deref())} }
                                td { class: "audit-reason", "{item.reason}" }
                                td { {item.operator_name.clone().unwrap_or_else(|| crate::app::short_id(item.operator_user_id.unwrap_or_default()))} }
                                td { class: "audit-warehouses",
                                    span { {warehouse_name(&warehouses(), item.warehouse_id.unwrap_or_default())} }
                                    if item.target_warehouse_id.is_some() {
                                        span { " → {warehouse_name(&warehouses(), item.target_warehouse_id.unwrap_or_default())}" }
                                    }
                                    if item.transit_warehouse_id.is_some() {
                                        span { "（经 {warehouse_name(&warehouses(), item.transit_warehouse_id.unwrap_or_default())}）" }
                                    }
                                }
                            }
                        }
                    }
                }
                if release_audits().is_empty() { div { class: "empty", "当前范围内没有过期批次放行记录。" } }
            }
            Pagination { total: audit_total(), offset: offset(), limit: 20, on_change: move |value| offset.set(value) }
        }
    }
}

#[component]
fn ReconciliationPanel(
    report: StockReconciliationReportDto,
    warehouses: Vec<WarehouseDto>,
    on_refresh: EventHandler<()>,
) -> Element {
    let headline = if report.balanced {
        "对账通过：库存数量、金额与流水一致。".to_string()
    } else {
        format!(
            "发现 {} 项差异，请按下列定位核查；系统不会自动改账。",
            report.issues_total
        )
    };
    rsx! {
        div { class: if report.balanced { "alert success" } else { "alert error" },
            strong { "{headline}" }
            span { class: "muted", " 本检查只读，不修改库存、流水或成本；差异需通过审批后的调整/冲销处理。" }
        }
        div { class: "alert-summary-grid",
            div { class: "summary-card", strong { "{report.stocks_scanned}" }, span { "库存行" } }
            div { class: "summary-card", strong { "{report.flows_scanned}" }, span { "数量流水" } }
            div { class: "summary-card", strong { "{report.cost_flows_scanned}" }, span { "未冲销成本流水" } }
        }
        div { class: "recon-counts",
            span { class: "tag", "数量差异 {report.quantity_issues}" }
            span { class: "tag amber", "金额差异 {report.cost_issues}" }
            span { class: "tag red", "流水余额 {report.flow_balance_issues}" }
            span { class: "tag red", "孤儿流水 {report.orphan_flow_issues}" }
            button { class: "ghost", onclick: move |_| on_refresh.call(()), "重新对账" }
        }
        if report.truncated {
            div { class: "alert error", "差异超过 200 条，当前仅显示前 200 条；请按仓库或 SKU 缩小范围后重试。" }
        }
        div { class: "table-wrap",
            table {
                thead { tr { th { "类型" } th { "商品 / 批次" } th { "仓库" } th { "期望" } th { "账面" } th { "差额（账面−期望）" } th { "来源 / 说明" } } }
                tbody {
                    for issue in report.issues.clone() {
                        tr { key: "{issue.kind}-{issue.flow_id:?}-{issue.stock_id:?}",
                            td { span { class: if issue.kind == "quantity_mismatch" { "tag amber" } else { "tag red" }, "{recon_issue_label(&issue.kind)}" } }
                            td {
                                strong { "{issue.sku_code}" }
                                span { class: "muted setting-key-sub", "{issue.sku_name} · {batch_label(&issue.batch_no)}" }
                            }
                            td { {warehouse_name(&warehouses, issue.warehouse_id)} }
                            td { "{issue.expected}" }
                            td { "{issue.actual}" }
                            td { strong { "{issue.difference}" } }
                            td { class: "audit-reason",
                                span { "{issue.message}" }
                                if let (Some(kind), Some(id)) = (issue.reference_type, issue.reference_id) {
                                    span { class: "muted setting-key-sub", "{kind} · {id}" }
                                }
                            }
                        }
                    }
                }
            }
            if report.issues.is_empty() { div { class: "empty", "未发现数量、金额或流水余额差异。" } }
        }
    }
}

fn recon_issue_label(kind: &str) -> &'static str {
    match kind {
        "quantity_mismatch" => "数量不一致",
        "cost_mismatch" => "金额不一致",
        "flow_balance_mismatch" => "流水余额异常",
        "orphan_flow" => "孤儿流水",
        _ => "未知差异",
    }
}

fn release_stage_label(stage: Option<&str>) -> String {
    match stage {
        Some("receive_transit") => "在途到货放行".into(),
        Some(other) => other.to_string(),
        None => "单据执行出库".into(),
    }
}

fn stock_bill_type_label(kind: &str) -> String {
    match kind {
        "sale_out" => "销售出库".into(),
        "transfer" => "调拨".into(),
        "return_out" => "采购退货".into(),
        "damage" => "报损报溢".into(),
        _ => kind.to_string(),
    }
}

#[component]
fn AdjustForm(
    products: Vec<ProductDto>,
    warehouses: Vec<WarehouseDto>,
    on_saved: EventHandler<()>,
) -> Element {
    let mut warehouse_id = use_signal(String::new);
    let mut product_id = use_signal(String::new);
    let mut quantity = use_signal(String::new);
    let mut note = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut units = use_signal(Vec::<ProductUnitDto>::new);
    let mut unit_id = use_signal(String::new);

    use_effect(move || {
        let product_id = product_id();
        units.set(Vec::new());
        unit_id.set(String::new());
        if product_id.is_empty() {
            return;
        }
        spawn(async move {
            let Ok(product_id) = product_id.parse::<Uuid>() else {
                return;
            };
            if let Ok(items) = ApiClient::new().product_units(product_id).await {
                if let Some(base) = items.iter().find(|unit| unit.is_base) {
                    unit_id.set(base.id.to_string());
                }
                units.set(items);
            }
        });
    });

    let selected_unit = units()
        .into_iter()
        .find(|unit| unit.id.to_string() == unit_id());
    let base_quantity = quantity()
        .parse::<Decimal>()
        .ok()
        .zip(selected_unit.as_ref().map(|unit| unit.factor_to_base))
        .map(|(quantity, factor)| (quantity * factor).round_dp(4));
    let unit_label = selected_unit
        .as_ref()
        .map(|unit| unit.name.clone())
        .unwrap_or_default();
    let factor_label = selected_unit
        .as_ref()
        .map(|unit| unit.factor_to_base.to_string())
        .unwrap_or_default();

    rsx! {
        form {
            class: "panel",
            onsubmit: move |event: Event<FormData>| {
                event.prevent_default();
                let quantity = match quantity().parse::<Decimal>() {
                    Ok(value) if value != Decimal::ZERO => value,
                    _ => { error.set(Some("调整数量必须是非零定点数".into())); return; }
                };
                let (Ok(warehouse_id), Ok(unit_id), Ok(product_id)) = (
                    warehouse_id().parse::<Uuid>(), unit_id().parse::<Uuid>(), product_id().parse::<Uuid>(),
                ) else {
                    error.set(Some("请选择仓库、商品和调整单位".into()));
                    return;
                };
                let request = AdjustStockRequest {
                    warehouse_id, product_id, quantity, unit_id: Some(unit_id),
                    note: (!note().trim().is_empty()).then(|| note().trim().to_string()),
                };
                busy.set(true);
                spawn(async move {
                    match ApiClient::new().adjust_stock(request).await {
                        Ok(_) => on_saved.call(()),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            h3 { "库存调整" }
            p { class: "muted", "正数表示入库，负数表示出库。调整与库存台账在同一事务中提交。" }
            div { class: "form-grid",
                label { "仓库"
                    select { value: "{warehouse_id}", onchange: move |e| warehouse_id.set(e.value()),
                        option { value: "", "请选择" }
                        for item in warehouses.clone().into_iter().filter(|item| item.active) { option { key: "{item.id}", value: "{item.id}", "{item.name}" } }
                    }
                }
                label { "商品"
                    select { value: "{product_id}", onchange: move |e| product_id.set(e.value()),
                        option { value: "", "请选择" }
                        for item in products.clone().into_iter().filter(|item| item.active) { option { key: "{item.id}", value: "{item.id}", "{item.name}（{item.sku}）" } }
                    }
                }
                label { "调整单位"
                    select { value: "{unit_id}", onchange: move |event| unit_id.set(event.value()),
                        option { value: "", "请选择" }
                        for unit in units().into_iter().filter(|unit| unit.active) {
                            option { key: "{unit.id}", value: "{unit.id}", "{unit.name}（1 {unit.name} = {unit.factor_to_base} 基准单位）" }
                        }
                    }
                }
                label { "调整数量" input { placeholder: "例如 10 或 -2", value: "{quantity}", oninput: move |e| quantity.set(e.value()) } }
                label { "基准数量预览"
                    p { class: "conversion-preview",
                        if let Some(value) = base_quantity {
                            "{quantity()} {unit_label} × {factor_label} = {value} 基准单位"
                        } else { "选择单位并输入数量后显示" }
                    }
                }
                label { "备注" input { value: "{note}", oninput: move |e| note.set(e.value()) } }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions", button { class: "primary", disabled: busy(), "确认调整" } }
        }
    }
}

fn product_name(products: &[ProductDto], id: Uuid) -> String {
    products
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.name.clone())
        .unwrap_or_else(|| crate::app::short_id(id))
}

fn warehouse_name(warehouses: &[WarehouseDto], id: Uuid) -> String {
    warehouses
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.name.clone())
        .unwrap_or_else(|| crate::app::short_id(id))
}

fn sku_code(skus: &[SkuDto], id: Uuid) -> String {
    skus.iter()
        .find(|item| item.id == id)
        .map(|item| item.sku_code.clone())
        .unwrap_or_else(|| crate::app::short_id(id))
}

fn batch_label(batch_no: &str) -> String {
    if batch_no.trim().is_empty() {
        "无批次".into()
    } else {
        batch_no.to_string()
    }
}

fn movement_quantity(item: &StockMovementDto) -> Decimal {
    if matches!(
        item.movement_type.as_str(),
        "sales_shipment" | "adjustment_out"
    ) {
        -item.quantity
    } else {
        item.quantity
    }
}

fn movement_label(kind: &str) -> String {
    match kind {
        "purchase_receipt" => "采购入库".into(),
        "sales_shipment" => "销售出库".into(),
        "adjustment_in" => "调整入库".into(),
        "adjustment_out" => "调整出库".into(),
        "adjustment" => "库存调整".into(),
        _ => kind.to_string(),
    }
}
