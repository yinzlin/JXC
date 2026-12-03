use dioxus::prelude::*;
use jxc_contracts::*;
use serde_json::Value;

use crate::api::ApiClient;

/// 配置键的中文显示名称
fn setting_key_label(key: &str) -> String {
    match key {
        "inventory.costing_method" => "成本核算方式".into(),
        "industry.food.enabled" => "食品行业扩展".into(),
        "document.number.purchase_order" => "采购订单编号规则".into(),
        "document.number.sales_order" => "销售订单编号规则".into(),
        "print.template.default" => "默认打印模板".into(),
        "system.timezone" => "全局时区".into(),
        _ => key.to_string(),
    }
}

/// 配置值的中文语义显示
fn setting_value_display(key: &str, value: &Value) -> String {
    match key {
        "inventory.costing_method" => match value.as_str() {
            Some("moving_average") => "移动平均法".into(),
            Some(other) => other.to_string(),
            None => value.to_string(),
        },
        "industry.food.enabled" => match value.as_bool() {
            Some(true) => "已启用".into(),
            Some(false) => "已关闭".into(),
            None => value.to_string(),
        },
        "system.timezone" => match value.as_str() {
            Some("Asia/Shanghai") => "北京时间（UTC+8）".into(),
            Some(other) => other.to_string(),
            None => value.to_string(),
        },
        _ => serde_json::to_string_pretty(value).unwrap_or_default(),
    }
}

#[component]
pub(super) fn SettingsPanel(
    admin: bool,
    revision: Signal<u64>,
    on_notice: EventHandler<String>,
) -> Element {
    let mut items = use_signal(Vec::<SystemSettingDto>::new);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut editor = use_signal(|| None::<Option<SystemSettingDto>>);
    let tz_offset = use_context::<Signal<i64>>();

    use_effect(move || {
        let _ = revision();
        loading.set(true);
        error.set(None);
        spawn(async move {
            match ApiClient::new().settings().await {
                Ok(value) => items.set(value),
                Err(message) => error.set(Some(message)),
            }
            loading.set(false);
        });
    });

    let saved = move |message: String| {
        editor.set(None);
        revision.set(revision() + 1);
        on_notice.call(message);
    };

    rsx! {
        div { class: "panel",
            div { class: "panel-header",
                div {
                    h3 { "系统参数" }
                    span { class: "muted", "配置值使用 JSON；成本核算参数当前不改变库存成本流水" }
                }
                div { class: "toolbar",
                    button { class: "ghost", onclick: move |_| revision.set(revision() + 1), "刷新" }
                    if admin {
                        button { class: "primary", onclick: move |_| editor.set(Some(None)), "新增参数" }
                    }
                }
            }
            div { class: "notice",
                span { class: "muted", "常用键：inventory.costing_method、industry.food.enabled、document.number.*、print.template.*" }
            }
            if let Some(value) = editor() {
                SettingEditor { value, on_saved: saved, on_cancel: move |_| editor.set(None) }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            if loading() {
                div { class: "loading", "正在加载系统参数…" }
            } else {
                div { class: "table-wrap", table {
                    thead { tr { th { "配置项" } th { "配置值" } th { "说明" } th { "更新时间" } th { "操作" } } }
                    tbody {
                        for item in items() {
                            tr { key: "{item.setting_key}",
                                td {
                                    strong { "{setting_key_label(&item.setting_key)}" }
                                    span { class: "muted setting-key-sub", "{item.setting_key}" }
                                }
                                td { pre { class: "json-value", "{setting_value_display(&item.setting_key, &item.value)}" } }
                                td { {item.description.clone().unwrap_or_else(|| "—".into())} }
                                td {
                                    {
                                        let local = item.updated_at + chrono::Duration::hours(tz_offset());
                                        local.format("%Y-%m-%d %H:%M").to_string()
                                    }
                                }
                                td {
                                    if admin {
                                        button {
                                            class: "ghost",
                                            onclick: {
                                                let value = item.clone();
                                                move |_| editor.set(Some(Some(value.clone())))
                                            },
                                            "编辑"
                                        }
                                    }
                                }
                            }
                        }
                    }
                } }
                if items().is_empty() { div { class: "empty", "暂无系统参数。" } }
            }
        }
    }
}

#[component]
fn SettingEditor(
    value: Option<SystemSettingDto>,
    on_saved: EventHandler<String>,
    on_cancel: EventHandler<()>,
) -> Element {
    let existing = value.clone();
    let mut key = use_signal(|| {
        existing
            .as_ref()
            .map(|item| item.setting_key.clone())
            .unwrap_or_default()
    });
    let mut json_value = use_signal(|| {
        existing
            .as_ref()
            .map(|item| serde_json::to_string_pretty(&item.value).unwrap_or_default())
            .unwrap_or_else(|| "null".into())
    });
    let mut description = use_signal(|| {
        existing
            .as_ref()
            .and_then(|item| item.description.clone())
            .unwrap_or_default()
    });
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let existing_key = existing.as_ref().map(|item| item.setting_key.clone());

    rsx! {
        form {
            class: "panel category-editor",
            onsubmit: move |event| {
                event.prevent_default();
                let setting_key = key().trim().to_string();
                if setting_key.is_empty() || setting_key.len() > 100 || setting_key.contains('/') {
                    error.set(Some("配置键长度为 1 到 100，且不能包含 /".into()));
                    return;
                }
                let value = match serde_json::from_str::<Value>(&json_value()) {
                    Ok(value) => value,
                    Err(message) => { error.set(Some(format!("配置值不是合法 JSON：{message}"))); return; }
                };
                let request = SaveSystemSettingRequest {
                    setting_key: setting_key.clone(),
                    value,
                    description: crate::catalog_ui::optional(description()),
                };
                busy.set(true);
                error.set(None);
                spawn(async move {
                    match ApiClient::new().save_setting(&setting_key, request).await {
                        Ok(_) => on_saved.call("系统参数已保存".into()),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            div { class: "panel-header",
                h3 { if existing.is_some() { "编辑系统参数" } else { "新增系统参数" } }
                button { r#type: "button", class: "ghost", onclick: move |_| on_cancel.call(()), "关闭" }
            }
            div { class: "form-grid",
                label { class: "span-2", "配置键" input { value: "{key}", disabled: existing_key.is_some(), oninput: move |event| key.set(event.value()) } }
                label { class: "span-2", "配置值（JSON）" textarea { value: "{json_value}", oninput: move |event| json_value.set(event.value()) } }
                label { class: "span-2", "说明" input { value: "{description}", oninput: move |event| description.set(event.value()) } }
            }
            p { class: "muted", "示例：成本核算方式填写 \"moving_average\"；食品扩展开关填写 true 或 false。" }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions", button { class: "primary", disabled: busy(), "保存参数" } }
        }
    }
}
