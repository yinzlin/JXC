use dioxus::prelude::*;
use jxc_contracts::*;
use serde_json::json;
use uuid::Uuid;

use crate::api::ApiClient;

#[component]
pub fn FoodExtensionPage(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let mut state = use_signal(|| None::<FoodExtensionStateDto>);
    let mut products = use_signal(Vec::<ProductDto>::new);
    let mut loading = use_signal(|| true);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut revision = use_signal(|| 0_u64);
    let mut editor = use_signal(|| None::<Option<FoodProductProfileDto>>);
    let admin = user.is_admin();

    use_effect(move || {
        let _ = revision();
        loading.set(true);
        error.set(None);
        spawn(async move {
            let api = ApiClient::new();
            match (api.food_extension_state().await, api.products("").await) {
                (Ok(value), Ok(product_page)) => {
                    state.set(Some(value));
                    products.set(product_page.items);
                }
                (Err(message), _) | (_, Err(message)) => error.set(Some(message)),
            }
            loading.set(false);
        });
    });

    let saved = move |message: String| {
        editor.set(None);
        revision.set(revision() + 1);
        on_notice.call(message);
    };

    let toggle_enabled = move |_| {
        if busy() {
            return;
        }
        let Some(current) = state() else {
            return;
        };
        let enabled = !current.enabled;
        busy.set(true);
        error.set(None);
        spawn(async move {
            let result = ApiClient::new()
                .save_setting(
                    "industry.food.enabled",
                    SaveSystemSettingRequest {
                        setting_key: "industry.food.enabled".into(),
                        value: json!(enabled),
                        description: Some("食品行业可选扩展开关".into()),
                    },
                )
                .await;
            match result {
                Ok(_) => {
                    revision.set(revision() + 1);
                    on_notice.call(if enabled {
                        "食品行业扩展已启用".into()
                    } else {
                        "食品行业扩展已停用，历史档案仍保留".into()
                    });
                }
                Err(message) => error.set(Some(message)),
            }
            busy.set(false);
        });
    };

    rsx! {
        div {
            div { class: "panel-header",
                div {
                    h3 { "食品行业扩展" }
                    span { class: "muted", "独立于通用商品主表，默认关闭，按租户启用" }
                }
                if admin {
                    button {
                        class: if state().is_some_and(|value| value.enabled) { "ghost" } else { "primary" },
                        disabled: busy() || state().is_none(),
                        onclick: toggle_enabled,
                        if state().is_some_and(|value| value.enabled) { "停用扩展" } else { "启用扩展" }
                    }
                }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            if loading() {
                div { class: "panel loading", "正在加载食品扩展…" }
            } else if let Some(current) = state() {
                div { class: "panel",
                    div { class: "panel-header",
                        div {
                            h3 { "能力边界" }
                            span { class: "muted", "批次、效期、产地和检疫配置不改变通用库存流水结构" }
                        }
                        span { class: if current.enabled { "tag green" } else { "tag" }, if current.enabled { "已启用" } else { "未启用" } }
                    }
                    div { class: "capability-grid",
                        for capability in current.capability_catalog {
                            div { class: "capability-card", key: "{capability.code}",
                                strong { "{capability.name}" }
                                p { class: "muted", "{capability.description}" }
                            }
                        }
                    }
                    if !current.enabled {
                        div { class: "empty",
                            p { "通用版默认不包含食品行业字段。启用后可为指定商品维护保质期、产地、过敏原和储存条件。" }
                            p { class: "muted", "当前仅完成档案与能力开关；完整批次库存、效期预警和检疫流程尚未接入。" }
                            if !admin { p { "请联系管理员启用食品行业扩展。" } }
                        }
                    } else {
                        div { class: "panel-header",
                            div {
                                h3 { "食品商品档案" }
                                span { class: "muted", "共 {current.profiles.len()} 条" }
                            }
                            if admin && !products().is_empty() {
                                button { class: "primary", onclick: move |_| editor.set(Some(None)), "新增食品档案" }
                            }
                        }
                        if let Some(value) = editor() {
                            FoodProfileEditor {
                                value,
                                products: products(),
                                on_saved: saved,
                                on_cancel: move |_| editor.set(None),
                            }
                        }
                        div { class: "table-wrap", table {
                            thead { tr { th { "商品" } th { "保质期" } th { "产地" } th { "储存条件" } th { "能力" } th { "状态" } th { "操作" } } }
                            tbody {
                                for profile in current.profiles.iter().cloned() {
                                    tr { key: "{profile.id}",
                                        td { strong { {product_name(&products(), profile.product_id)} } }
                                        td { {profile.shelf_life_days.map(|days| format!("{days} 天")).unwrap_or_else(|| "—".into())} }
                                        td { {profile.origin.clone().unwrap_or_else(|| "—".into())} }
                                        td { {profile.storage_condition.clone().unwrap_or_else(|| "—".into())} }
                                        td { {capability_names(&profile.capabilities)} }
                                        td { span { class: if profile.active { "tag green" } else { "tag" }, if profile.active { "启用" } else { "停用" } } }
                                        td {
                                            if admin {
                                                button {
                                                    class: "ghost",
                                                    onclick: {
                                                        let value = profile.clone();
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
                        if current.profiles.is_empty() { div { class: "empty", "暂无食品商品档案。" } }
                    }
                }
            }
        }
    }
}

#[component]
fn FoodProfileEditor(
    value: Option<FoodProductProfileDto>,
    products: Vec<ProductDto>,
    on_saved: EventHandler<String>,
    on_cancel: EventHandler<()>,
) -> Element {
    let existing = value.clone();
    let mut product_id = use_signal(|| {
        existing
            .as_ref()
            .map(|item| item.product_id.to_string())
            .or_else(|| products.first().map(|item| item.id.to_string()))
            .unwrap_or_default()
    });
    let mut shelf_life_input = use_signal(|| {
        existing
            .as_ref()
            .and_then(|item| item.shelf_life_days)
            .map(|days| days.to_string())
            .unwrap_or_default()
    });
    let mut capabilities = use_signal(|| {
        existing
            .as_ref()
            .map(|item| item.capabilities)
            .unwrap_or_default()
    });
    let mut storage_condition = use_signal(|| {
        existing
            .as_ref()
            .and_then(|item| item.storage_condition.clone())
            .unwrap_or_default()
    });
    let mut origin = use_signal(|| {
        existing
            .as_ref()
            .and_then(|item| item.origin.clone())
            .unwrap_or_default()
    });
    let mut allergens = use_signal(|| {
        existing
            .as_ref()
            .and_then(|item| item.allergens.clone())
            .unwrap_or_default()
    });
    let mut active = use_signal(|| existing.as_ref().map(|item| item.active).unwrap_or(true));
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    rsx! {
        form {
            class: "panel category-editor",
            onsubmit: move |event| {
                event.prevent_default();
                let product_id = match product_id().trim().parse::<Uuid>() {
                    Ok(id) => id,
                    Err(_) => { error.set(Some("请选择商品".into())); return; }
                };
                let shelf_life_days = if shelf_life_input().trim().is_empty() {
                    None
                } else {
                    match shelf_life_input().trim().parse::<i32>() {
                        Ok(days) if (1..=36_500).contains(&days) => Some(days),
                        _ => { error.set(Some("保质期必须是 1 到 36500 的整数".into())); return; }
                    }
                };
                if capabilities().track_expiry && shelf_life_days.is_none() {
                    error.set(Some("启用效期管理时必须填写保质期".into()));
                    return;
                }
                if capabilities().require_origin && origin().trim().is_empty() {
                    error.set(Some("要求产地时必须填写产地".into()));
                    return;
                }
                let request = SaveFoodProductProfileRequest {
                    shelf_life_days,
                    capabilities: capabilities(),
                    storage_condition: crate::catalog_ui::optional(storage_condition()),
                    origin: crate::catalog_ui::optional(origin()),
                    allergens: crate::catalog_ui::optional(allergens()),
                    active: active(),
                };
                busy.set(true);
                error.set(None);
                spawn(async move {
                    match ApiClient::new().save_food_product_profile(product_id, request).await {
                        Ok(_) => on_saved.call("食品商品档案已保存".into()),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            div { class: "panel-header",
                h3 { if existing.is_some() { "编辑食品商品档案" } else { "新增食品商品档案" } }
                button { r#type: "button", class: "ghost", onclick: move |_| on_cancel.call(()), "关闭" }
            }
            div { class: "form-grid",
                label { class: "span-2", "商品"
                    select { value: "{product_id}", disabled: existing.is_some(), onchange: move |event| product_id.set(event.value()),
                        for product in products {
                            option { key: "{product.id}", value: "{product.id}", "{product.sku} · {product.display_name}" }
                        }
                    }
                }
                label { "保质期（天）" input { value: "{shelf_life_input}", oninput: move |event| shelf_life_input.set(event.value()) } }
                label { "储存条件" input { value: "{storage_condition}", oninput: move |event| storage_condition.set(event.value()) } }
                label { "产地" input { value: "{origin}", oninput: move |event| origin.set(event.value()) } }
                label { "过敏原" input { value: "{allergens}", oninput: move |event| allergens.set(event.value()) } }
                label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用档案" }
            }
            fieldset { class: "role-fieldset",
                legend { "可选能力" }
                div { class: "filter-controls",
                    for (field, label) in [
                        ("track_batch", "批次管理"),
                        ("track_expiry", "效期管理"),
                        ("require_origin", "要求产地"),
                        ("require_quarantine", "要求检疫信息"),
                    ] {
                        label { class: "check-line", key: "{field}",
                            input {
                                r#type: "checkbox",
                                checked: capability_value(capabilities(), field),
                                onchange: move |event| {
                                    let mut next = capabilities();
                                    set_capability(&mut next, field, event.checked());
                                    capabilities.set(next);
                                },
                            }
                            "{label}"
                        }
                    }
                }
            }
            p { class: "muted", "能力开关仅作为后续库存与单据校验边界，当前不会自动生成批次或效期流水。" }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions", button { class: "primary", disabled: busy(), "保存食品档案" } }
        }
    }
}

fn product_name(products: &[ProductDto], id: Uuid) -> String {
    products
        .iter()
        .find(|item| item.id == id)
        .map(|item| format!("{} · {}", item.sku, item.display_name))
        .unwrap_or_else(|| id.to_string())
}

fn capability_names(capabilities: &FoodCapabilities) -> String {
    let mut names = Vec::new();
    if capabilities.track_batch {
        names.push("批次");
    }
    if capabilities.track_expiry {
        names.push("效期");
    }
    if capabilities.require_origin {
        names.push("产地");
    }
    if capabilities.require_quarantine {
        names.push("检疫");
    }
    if names.is_empty() {
        "基础档案".into()
    } else {
        names.join("、")
    }
}

fn capability_value(capabilities: FoodCapabilities, field: &str) -> bool {
    match field {
        "track_batch" => capabilities.track_batch,
        "track_expiry" => capabilities.track_expiry,
        "require_origin" => capabilities.require_origin,
        "require_quarantine" => capabilities.require_quarantine,
        _ => false,
    }
}

fn set_capability(capabilities: &mut FoodCapabilities, field: &str, value: bool) {
    match field {
        "track_batch" => capabilities.track_batch = value,
        "track_expiry" => capabilities.track_expiry = value,
        "require_origin" => capabilities.require_origin = value,
        "require_quarantine" => capabilities.require_quarantine = value,
        _ => {}
    }
}
