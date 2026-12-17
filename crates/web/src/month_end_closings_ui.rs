use dioxus::prelude::*;
use jxc_contracts::{
    CreateMonthEndClosingRequest, CurrentUser, MonthEndClosingDto, SkuDto, WarehouseDto,
};

use crate::api::ApiClient;

#[component]
pub(super) fn MonthEndClosingsPage(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let admin = user.is_admin();
    let mut closings = use_signal(Vec::<MonthEndClosingDto>::new);
    let mut warehouses = use_signal(Vec::<WarehouseDto>::new);
    let mut skus = use_signal(Vec::<SkuDto>::new);
    let mut period = use_signal(|| chrono::Utc::now().format("%Y-%m").to_string());
    let mut warehouse_id = use_signal(String::new);
    let mut sku_id = use_signal(String::new);
    let mut loading = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut revision = use_signal(|| 0_u64);

    use_effect(move || {
        let _ = revision();
        loading.set(true);
        error.set(None);
        spawn(async move {
            let api = ApiClient::new();
            match api.month_end_closings(None, None, None).await {
                Ok(page) => closings.set(page.items),
                Err(message) => error.set(Some(message)),
            }
            if let Ok(page) = api.warehouses("").await {
                warehouses.set(page.items);
            }
            if let Ok(items) = api.skus().await {
                skus.set(items);
            }
            loading.set(false);
        });
    });

    let mut reload = move || revision.set(revision() + 1);
    let filter = period();

    rsx! {
        div { class: "panel month-end-closings",
            div { class: "panel-header",
                div {
                    h3 { "月结与全月一次加权平均" }
                    span { class: "muted", "暂估出库保留原流水；复核锁定后按批次生成零数量差异调整，反结账冲销后可重算" }
                }
                button { class: "ghost", disabled: loading(), onclick: move |_| reload(), "刷新" }
            }
            if admin {
                form {
                    class: "form-grid",
                    onsubmit: move |event| {
                        event.prevent_default();
                        let request = CreateMonthEndClosingRequest {
                            period: period(),
                            warehouse_id: warehouse_id(),
                            sku_id: sku_id(),
                        };
                        busy.set(true);
                        error.set(None);
                        spawn(async move {
                            match ApiClient::new().calculate_month_end_closing(request).await {
                                Ok(_) => {
                                    on_notice.call("月结计算完成，请复核后锁定".to_string());
                                    revision.set(revision() + 1);
                                }
                                Err(message) => error.set(Some(message)),
                            }
                            busy.set(false);
                        });
                    },
                    label { "会计期间（YYYY-MM）"
                        input { value: "{period}", oninput: move |event| period.set(event.value()) }
                    }
                    label { "仓库"
                        select { value: "{warehouse_id}", oninput: move |event| warehouse_id.set(event.value()),
                            option { value: "", "请选择仓库" }
                            for item in warehouses() {
                                option { value: "{item.id}", "{item.code} {item.name}" }
                            }
                        }
                    }
                    label { "SKU"
                        select { value: "{sku_id}", oninput: move |event| sku_id.set(event.value()),
                            option { value: "", "请选择 SKU" }
                            for item in skus() {
                                option { value: "{item.id}", "{item.sku_code}" }
                            }
                        }
                    }
                    div { class: "span-2 form-actions",
                        button {
                            class: "primary", disabled: busy(),
                            "计算月结"
                        }
                    }
                }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            if loading() { div { class: "empty", "正在加载月结记录…" } }
            div { class: "table-wrap", table {
                thead { tr {
                    th { "期间" } th { "范围" } th { "状态" } th { "可供发出" }
                    th { "月末单价" } th { "出库暂估/最终" } th { "期末金额" }
                    th { "差异调整" } th { "差异明细" } th { "操作" }
                } }
                tbody {
                    for item in closings().iter().filter(|item| filter.is_empty() || item.period.contains(&filter)) {
                        tr { key: "{item.id}",
                            td { "{item.period}" }
                            td {
                                div { "{warehouse_name(&warehouses(), &item.warehouse_id)}" }
                                div { class: "muted", "{sku_name(&skus(), &item.sku_id)}" }
                            }
                            td { "{closing_status_label(&item.status)}" }
                            td {
                                div { "{item.available_quantity}" }
                                div { class: "muted", "{item.available_amount}" }
                            }
                            td { "{item.final_average_cost}" }
                            td {
                                div { "暂估 {item.provisional_issue_amount}" }
                                div { "最终 {item.final_issue_amount}" }
                            }
                            td {
                                div { "调整前 {item.ending_amount_before}" }
                                div { "调整后 {item.ending_amount_after}" }
                            }
                            td { "{item.inventory_adjustment_amount}" }
                            td {
                                if item.lines.is_empty() {
                                    "—"
                                } else {
                                    for line in item.lines.iter() {
                                        div { class: "muted",
                                            "{line.quantity} × {line.provisional_unit_cost} → {line.final_unit_cost}（差异 {line.adjustment_amount}）"
                                        }
                                    }
                                }
                            }
                            td {
                                ClosingActionButtons {
                                    id: item.id.clone(),
                                    status: item.status.clone(),
                                    admin,
                                    on_done: reload,
                                }
                            }
                        }
                    }
                }
            } }
            if closings().is_empty() { div { class: "empty", "暂无月结记录。" } }
        }
    }
}

#[component]
fn ClosingActionButtons(
    id: String,
    status: String,
    admin: bool,
    on_done: EventHandler<()>,
) -> Element {
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let review_id = id.clone();
    let lock_id = id.clone();
    let reopen_id = id.clone();

    rsx! {
        div { class: "decision-form",
            if admin && status == "calculated" {
                button {
                    class: "primary", disabled: busy(),
                    onclick: move |_| {
                        let id = review_id.clone();
                        busy.set(true);
                        error.set(None);
                        spawn(async move {
                            match ApiClient::new()
                                .month_end_closing_action(&id, "review", None)
                                .await
                            {
                                Ok(_) => on_done.call(()),
                                Err(message) => error.set(Some(message)),
                            }
                            busy.set(false);
                        });
                    },
                    "复核"
                }
            }
            if admin && status == "reviewed" {
                button {
                    class: "primary", disabled: busy(),
                    onclick: move |_| {
                        let id = lock_id.clone();
                        busy.set(true);
                        error.set(None);
                        spawn(async move {
                            match ApiClient::new()
                                .month_end_closing_action(&id, "lock", None)
                                .await
                            {
                                Ok(_) => on_done.call(()),
                                Err(message) => error.set(Some(message)),
                            }
                            busy.set(false);
                        });
                    },
                    "锁定"
                }
            }
            if admin && status == "locked" {
                input {
                    value: "{reason}",
                    placeholder: "反结账原因",
                    oninput: move |event| reason.set(event.value()),
                }
                button {
                    class: "ghost", disabled: busy() || reason().trim().is_empty(),
                    onclick: move |_| {
                        let id = reopen_id.clone();
                        let reason = Some(reason());
                        busy.set(true);
                        error.set(None);
                        spawn(async move {
                            match ApiClient::new()
                                .month_end_closing_action(&id, "reopen", reason)
                                .await
                            {
                                Ok(_) => on_done.call(()),
                                Err(message) => error.set(Some(message)),
                            }
                            busy.set(false);
                        });
                    },
                    "反结账"
                }
            }
            if !admin { span { class: "muted", "只读" } }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
        }
    }
}

fn closing_status_label(status: &str) -> &'static str {
    match status {
        "calculated" => "待复核",
        "reviewed" => "已复核待锁定",
        "locked" => "已锁定",
        "reopened" => "已反结账",
        _ => "未知",
    }
}

fn warehouse_name(items: &[WarehouseDto], id: &str) -> String {
    items
        .iter()
        .find(|item| item.id.to_string() == id)
        .map(|item| format!("{} {}", item.code, item.name))
        .unwrap_or_else(|| id.to_string())
}

fn sku_name(items: &[SkuDto], id: &str) -> String {
    items
        .iter()
        .find(|item| item.id.to_string() == id)
        .map(|item| item.sku_code.clone())
        .unwrap_or_else(|| id.to_string())
}
