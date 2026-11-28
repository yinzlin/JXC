use dioxus::prelude::*;
use jxc_contracts::*;

use crate::{
    api::ApiClient,
    layout::{MasterKind, Pagination},
};

#[component]
pub fn MasterDataPage(
    kind: MasterKind,
    user: CurrentUser,
    on_notice: EventHandler<String>,
) -> Element {
    let mut keyword = use_signal(String::new);
    let mut revision = use_signal(|| 0_u64);
    let mut products = use_signal(Vec::<ProductDto>::new);
    let mut warehouses = use_signal(Vec::<WarehouseDto>::new);
    let mut partners = use_signal(Vec::<PartnerDto>::new);
    let mut total = use_signal(|| 0_i64);
    let mut offset = use_signal(|| 0_i64);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);

    use_effect(move || {
        let keyword = keyword();
        let offset = offset();
        let _ = revision();
        loading.set(true);
        error.set(None);
        spawn(async move {
            let result = match kind {
                MasterKind::Products => ApiClient::new()
                    .products_page(&keyword, 20, offset)
                    .await
                    .map(|page| {
                        total.set(page.total);
                        products.set(page.items);
                    }),
                MasterKind::Warehouses => ApiClient::new()
                    .warehouses_page(&keyword, 20, offset)
                    .await
                    .map(|page| {
                        total.set(page.total);
                        warehouses.set(page.items);
                    }),
                MasterKind::Partners => ApiClient::new()
                    .partners_page(&keyword, 20, offset)
                    .await
                    .map(|page| {
                        total.set(page.total);
                        partners.set(page.items);
                    }),
            };
            if let Err(message) = result {
                error.set(Some(message));
            }
            loading.set(false);
        });
    });

    let saved = move |message: String| {
        show_form.set(false);
        offset.set(0);
        revision.set(revision() + 1);
        on_notice.call(message);
    };

    let title = match kind {
        MasterKind::Products => "商品",
        MasterKind::Warehouses => "仓库",
        MasterKind::Partners => "往来单位",
    };

    rsx! {
        div { class: "panel-header",
            div {
                h3 { "{title}列表" }
                span { class: "muted", "共 {total()} 条，每页 20 条" }
            }
            if user.is_admin() {
                button { class: "primary", onclick: move |_| show_form.set(true), "新增{title}" }
            }
        }
        div { class: "panel",
            div { class: "toolbar",
                input {
                    placeholder: "搜索名称、编码或 SKU",
                    value: "{keyword}",
                    oninput: move |event| { keyword.set(event.value()); offset.set(0); },
                }
                button { class: "ghost", onclick: move |_| revision.set(revision() + 1), "刷新" }
            }
        }
        if show_form() {
            match kind {
                MasterKind::Products => rsx! { ProductForm { on_saved: saved } },
                MasterKind::Warehouses => rsx! { WarehouseForm { on_saved: saved } },
                MasterKind::Partners => rsx! { PartnerForm { on_saved: saved } },
            }
        }
        if let Some(message) = error() {
            div { class: "alert error", "{message}" }
        }
        if loading() {
            div { class: "panel loading", "正在加载…" }
        } else {
            div {
            match kind {
                MasterKind::Products => rsx! {
                    div { class: "table-wrap",
                        table {
                            thead { tr { th { "SKU" } th { "名称" } th { "规格" } th { "单位" } th { "状态" } th { "操作" } } }
                            tbody {
                                for item in products() {
                                    tr { key: "{item.id}",
                                        td { strong { "{item.sku}" } }
                                        td { "{item.name}" }
                                        td { {item.specification.clone().unwrap_or_else(|| "—".into())} }
                                        td { "{item.unit}" }
                                        td { span { class: if item.active { "tag green" } else { "tag" }, if item.active { "启用" } else { "停用" } } }
                                        td {
                                            if user.is_admin() {
                                                button {
                                                    class: "ghost",
                                                    onclick: {
                                                        let item = item.clone();
                                                        move |_| {
                                                            let item = item.clone();
                                                            spawn(async move {
                                                                let request = UpdateProductRequest {
                                                                    name: item.name.clone(),
                                                                    specification: item.specification.clone(),
                                                                    unit: item.unit.clone(),
                                                                    active: !item.active,
                                                                    metadata: item.metadata.clone(),
                                                                };
                                                                match ApiClient::new().update_product(item.id, request).await {
                                                                    Ok(_) => { revision.set(revision() + 1); on_notice.call("商品状态已更新".into()); }
                                                                    Err(message) => on_notice.call(message),
                                                                }
                                                            });
                                                        }
                                                    },
                                                    if item.active { "停用" } else { "启用" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if products().is_empty() { div { class: "empty", "暂无商品，请先新增基础资料。" } }
                    }
                },
                MasterKind::Warehouses => rsx! {
                    div { class: "table-wrap",
                        table {
                            thead { tr { th { "编码" } th { "名称" } th { "地址" } th { "状态" } th { "操作" } } }
                            tbody {
                                for item in warehouses() {
                                    tr { key: "{item.id}",
                                        td { strong { "{item.code}" } }
                                        td { "{item.name}" }
                                        td { {item.address.clone().unwrap_or_else(|| "—".into())} }
                                        td { span { class: if item.active { "tag green" } else { "tag" }, if item.active { "启用" } else { "停用" } } }
                                        td {
                                            if user.is_admin() {
                                                button {
                                                    class: "ghost",
                                                    onclick: {
                                                        let item = item.clone();
                                                        move |_| {
                                                            let item = item.clone();
                                                            spawn(async move {
                                                                let request = UpdateWarehouseRequest {
                                                                    name: item.name.clone(),
                                                                    address: item.address.clone(),
                                                                    active: !item.active,
                                                                };
                                                                match ApiClient::new().update_warehouse(item.id, request).await {
                                                                    Ok(_) => { revision.set(revision() + 1); on_notice.call("仓库状态已更新".into()); }
                                                                    Err(message) => on_notice.call(message),
                                                                }
                                                            });
                                                        }
                                                    },
                                                    if item.active { "停用" } else { "启用" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if warehouses().is_empty() { div { class: "empty", "暂无仓库，请先新增仓库。" } }
                    }
                },
                MasterKind::Partners => rsx! {
                    div { class: "table-wrap",
                        table {
                            thead { tr { th { "编码" } th { "名称" } th { "类型" } th { "联系人" } th { "电话" } th { "状态" } th { "操作" } } }
                            tbody {
                                for item in partners() {
                                    tr { key: "{item.id}",
                                        td { strong { "{item.code}" } }
                                        td { "{item.name}" }
                                        td { if item.kind == "supplier" { "供应商" } else { "客户" } }
                                        td { {item.contact_name.clone().unwrap_or_else(|| "—".into())} }
                                        td { {item.phone.clone().unwrap_or_else(|| "—".into())} }
                                        td { span { class: if item.active { "tag green" } else { "tag" }, if item.active { "启用" } else { "停用" } } }
                                        td {
                                            if user.is_admin() {
                                                button {
                                                    class: "ghost",
                                                    onclick: {
                                                        let item = item.clone();
                                                        move |_| {
                                                            let item = item.clone();
                                                            spawn(async move {
                                                                let request = UpdatePartnerRequest {
                                                                    name: item.name.clone(),
                                                                    contact_name: item.contact_name.clone(),
                                                                    phone: item.phone.clone(),
                                                                    active: !item.active,
                                                                };
                                                                match ApiClient::new().update_partner(item.id, request).await {
                                                                    Ok(_) => { revision.set(revision() + 1); on_notice.call("往来单位状态已更新".into()); }
                                                                    Err(message) => on_notice.call(message),
                                                                }
                                                            });
                                                        }
                                                    },
                                                    if item.active { "停用" } else { "启用" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if partners().is_empty() { div { class: "empty", "暂无往来单位，请先新增客户或供应商。" } }
                    }
                },
            }
            Pagination { total: total(), offset: offset(), limit: 20, on_change: move |value| offset.set(value) }
            }
        }
    }
}

#[component]
fn ProductForm(on_saved: EventHandler<String>) -> Element {
    let mut sku = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut specification = use_signal(String::new);
    let mut unit = use_signal(|| "件".to_string());
    let mut metadata = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);

    rsx! {
        form {
            class: "panel",
            onsubmit: move |event: Event<FormData>| {
                event.prevent_default();
                let metadata_value = if metadata().trim().is_empty() {
                    serde_json::json!({})
                } else {
                    match serde_json::from_str(&metadata()) {
                        Ok(value) => value,
                        Err(_) => { error.set(Some("扩展元数据必须是合法 JSON".into())); return; }
                    }
                };
                if sku().trim().is_empty() || name().trim().is_empty() || unit().trim().is_empty() {
                    error.set(Some("SKU、名称和单位不能为空".into()));
                    return;
                }
                busy.set(true);
                let request = CreateProductRequest {
                    sku: sku().trim().into(),
                    name: name().trim().into(),
                    specification: optional(specification()),
                    unit: unit().trim().into(),
                    metadata: metadata_value,
                };
                spawn(async move {
                    match ApiClient::new().create_product(request).await {
                        Ok(_) => on_saved.call("商品已创建".into()),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            h3 { "新增商品" }
            div { class: "form-grid",
                label { "SKU" input { value: "{sku}", oninput: move |e| sku.set(e.value()) } }
                label { "名称" input { value: "{name}", oninput: move |e| name.set(e.value()) } }
                label { "规格" input { value: "{specification}", oninput: move |e| specification.set(e.value()) } }
                label { "基础单位" input { value: "{unit}", oninput: move |e| unit.set(e.value()) } }
                label { class: "span-2", "扩展元数据（JSON，可选）"
                    textarea { placeholder: "{{\"color\":\"红色\"}}", value: "{metadata}", oninput: move |e| metadata.set(e.value()) }
                }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions",
                button { class: "primary", disabled: busy(), "保存商品" }
            }
        }
    }
}

#[component]
fn WarehouseForm(on_saved: EventHandler<String>) -> Element {
    let mut code = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut address = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);

    rsx! {
        form {
            class: "panel",
            onsubmit: move |event: Event<FormData>| {
                event.prevent_default();
                if code().trim().is_empty() || name().trim().is_empty() {
                    error.set(Some("编码和名称不能为空".into()));
                    return;
                }
                let request = CreateWarehouseRequest {
                    code: code().trim().into(), name: name().trim().into(), address: optional(address()),
                };
                spawn(async move {
                    match ApiClient::new().create_warehouse(request).await {
                        Ok(_) => on_saved.call("仓库已创建".into()),
                        Err(message) => error.set(Some(message)),
                    }
                });
            },
            h3 { "新增仓库" }
            div { class: "form-grid",
                label { "编码" input { value: "{code}", oninput: move |e| code.set(e.value()) } }
                label { "名称" input { value: "{name}", oninput: move |e| name.set(e.value()) } }
                label { class: "span-2", "地址" input { value: "{address}", oninput: move |e| address.set(e.value()) } }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions", button { class: "primary", "保存仓库" } }
        }
    }
}

#[component]
fn PartnerForm(on_saved: EventHandler<String>) -> Element {
    let mut kind = use_signal(|| "supplier".to_string());
    let mut code = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut contact_name = use_signal(String::new);
    let mut phone = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);

    rsx! {
        form {
            class: "panel",
            onsubmit: move |event: Event<FormData>| {
                event.prevent_default();
                if code().trim().is_empty() || name().trim().is_empty() {
                    error.set(Some("编码和名称不能为空".into()));
                    return;
                }
                let request = CreatePartnerRequest {
                    kind: kind(), code: code().trim().into(), name: name().trim().into(),
                    contact_name: optional(contact_name()), phone: optional(phone()),
                };
                spawn(async move {
                    match ApiClient::new().create_partner(request).await {
                        Ok(_) => on_saved.call("往来单位已创建".into()),
                        Err(message) => error.set(Some(message)),
                    }
                });
            },
            h3 { "新增往来单位" }
            div { class: "form-grid",
                label { "类型"
                    select { value: "{kind}", onchange: move |e| kind.set(e.value()),
                        option { value: "supplier", "供应商" }
                        option { value: "customer", "客户" }
                    }
                }
                label { "编码" input { value: "{code}", oninput: move |e| code.set(e.value()) } }
                label { "名称" input { value: "{name}", oninput: move |e| name.set(e.value()) } }
                label { "联系人" input { value: "{contact_name}", oninput: move |e| contact_name.set(e.value()) } }
                label { "电话" input { value: "{phone}", oninput: move |e| phone.set(e.value()) } }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions", button { class: "primary", "保存往来单位" } }
        }
    }
}

fn optional(value: String) -> Option<String> {
    let value = value.trim().to_string();
    (!value.is_empty()).then_some(value)
}
