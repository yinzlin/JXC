use dioxus::prelude::*;
use jxc_contracts::{
    CurrentUser, IssueSerialNumbersRequest, RegisterSerialNumbersRequest,
    ReturnSerialNumbersRequest, SerialNumberDto,
};

use crate::api::ApiClient;

#[component]
pub(super) fn SerialNumbersPage(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let admin = user.is_admin();
    let mut serials = use_signal(Vec::<SerialNumberDto>::new);
    let mut filter_status = use_signal(String::new);
    let mut sku_id = use_signal(String::new);
    let mut warehouse_id = use_signal(String::new);
    let mut register_numbers = use_signal(String::new);
    let mut register_cost_layer = use_signal(String::new);
    let mut issue_numbers = use_signal(String::new);
    let mut return_numbers = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut revision = use_signal(|| 0_u64);

    use_effect(move || {
        let _ = revision();
        let status = filter_status();
        let sku = sku_id();
        let sku_filter = if sku.trim().is_empty() {
            None
        } else {
            Some(sku)
        };
        spawn(async move {
            match ApiClient::new()
                .serial_numbers(
                    sku_filter.as_deref(),
                    None,
                    if status.trim().is_empty() {
                        None
                    } else {
                        Some(&status)
                    },
                )
                .await
            {
                Ok(page) => serials.set(page.items),
                Err(message) => {
                    serials.set(Vec::new());
                    error.set(Some(message));
                }
            }
        });
    });

    let mut reload = move || revision.set(revision() + 1);
    let split_numbers = |value: String| -> Vec<String> {
        value
            .split([',', '\n', '\r'])
            .map(|item| item.trim().to_string())
            .filter(|item| !item.is_empty())
            .collect()
    };

    rsx! {
        div { class: "panel serial-numbers",
            div { class: "panel-header",
                div {
                    h3 { "序列号" }
                    span { class: "muted", "租户内唯一；出库/回库状态一致，可与成本层绑定" }
                }
                button { class: "ghost", disabled: busy(), onclick: move |_| reload(), "刷新" }
            }
            div { class: "form-grid",
                label { "状态筛选"
                    select {
                        value: "{filter_status}",
                        oninput: move |e| filter_status.set(e.value()),
                        option { value: "", "全部" }
                        option { value: "in_stock", "在库" }
                        option { value: "issued", "已出库" }
                        option { value: "returned", "已回库" }
                    }
                }
                label { "SKU ID 筛选" input { value: "{sku_id}", oninput: move |e| sku_id.set(e.value()) } }
            }
            if let Some(message) = error() {
                div { class: "alert error", "{message}" }
            }
            if admin {
                form {
                    class: "form-grid",
                    onsubmit: move |event| {
                        event.prevent_default();
                        let numbers = split_numbers(register_numbers());
                        if sku_id().trim().is_empty() || warehouse_id().trim().is_empty() || numbers.is_empty() {
                            error.set(Some("SKU、仓库与至少一个序列号必须填写".into()));
                            return;
                        }
                        let request = RegisterSerialNumbersRequest {
                            sku_id: sku_id(),
                            warehouse_id: warehouse_id(),
                            serial_numbers: numbers,
                            cost_layer_id: if register_cost_layer().trim().is_empty() { None } else { Some(register_cost_layer()) },
                            remark: None,
                        };
                        busy.set(true);
                        error.set(None);
                        spawn(async move {
                            match ApiClient::new().register_serial_numbers(request).await {
                                Ok(_) => { on_notice.call("序列号已登记".into()); revision.set(revision() + 1); }
                                Err(message) => error.set(Some(message)),
                            }
                            busy.set(false);
                        });
                    },
                    label { "SKU ID" input { value: "{sku_id}", oninput: move |e| sku_id.set(e.value()) } }
                    label { "仓库 ID" input { value: "{warehouse_id}", oninput: move |e| warehouse_id.set(e.value()) } }
                    label { "序列号（逗号/换行分隔）" textarea { value: "{register_numbers}", oninput: move |e| register_numbers.set(e.value()) } }
                    label { "成本层 ID（可选）" input { value: "{register_cost_layer}", oninput: move |e| register_cost_layer.set(e.value()) } }
                    div { class: "form-actions", button { class: "primary", disabled: busy(), "登记序列号" } }
                }
                form {
                    class: "form-grid",
                    onsubmit: move |event| {
                        event.prevent_default();
                        let numbers = split_numbers(issue_numbers());
                        if numbers.is_empty() {
                            error.set(Some("请填写至少一个序列号".into()));
                            return;
                        }
                        let request = IssueSerialNumbersRequest {
                            serial_numbers: numbers,
                            cost_layer_id: None,
                            reference_type: "manual".into(),
                            reference_id: uuid::Uuid::new_v4().to_string(),
                        };
                        busy.set(true);
                        error.set(None);
                        spawn(async move {
                            match ApiClient::new().issue_serial_numbers(request).await {
                                Ok(_) => { on_notice.call("序列号已出库".into()); revision.set(revision() + 1); }
                                Err(message) => error.set(Some(message)),
                            }
                            busy.set(false);
                        });
                    },
                    label { "出库序列号" textarea { value: "{issue_numbers}", oninput: move |e| issue_numbers.set(e.value()) } }
                    div { class: "form-actions", button { class: "primary", disabled: busy(), "出库" } }
                }
                form {
                    class: "form-grid",
                    onsubmit: move |event| {
                        event.prevent_default();
                        let numbers = split_numbers(return_numbers());
                        if numbers.is_empty() {
                            error.set(Some("请填写至少一个序列号".into()));
                            return;
                        }
                        let request = ReturnSerialNumbersRequest {
                            serial_numbers: numbers,
                            reference_type: "manual".into(),
                            reference_id: uuid::Uuid::new_v4().to_string(),
                        };
                        busy.set(true);
                        error.set(None);
                        spawn(async move {
                            match ApiClient::new().return_serial_numbers(request).await {
                                Ok(_) => { on_notice.call("序列号已回库".into()); revision.set(revision() + 1); }
                                Err(message) => error.set(Some(message)),
                            }
                            busy.set(false);
                        });
                    },
                    label { "回库序列号" textarea { value: "{return_numbers}", oninput: move |e| return_numbers.set(e.value()) } }
                    div { class: "form-actions", button { class: "primary", disabled: busy(), "回库" } }
                }
            }
            div { class: "table-wrap", table {
                thead { tr {
                    th { "序列号" } th { "SKU" } th { "仓库" } th { "状态" }
                    th { "成本层" } th { "来源" } th { "创建时间" }
                } }
                tbody {
                    for serial in serials() {
                        tr { key: "{serial.id}",
                            td { "{serial.serial_no}" }
                            td { "{serial.sku_id}" }
                            td { "{serial.warehouse_id}" }
                            td { "{serial.status}" }
                            td { "{serial.cost_layer_id.clone().unwrap_or_default()}" }
                            td { "{serial.reference_type.clone().unwrap_or_default()}" }
                            td { "{serial.created_at}" }
                        }
                    }
                }
            } }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn serial_input_splits_and_trims() {
        let values = " A, B \nC "
            .split([',', '\n', '\r'])
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>();
        assert_eq!(values, vec!["A", "B", "C"]);
    }
}
