use dioxus::prelude::*;
use jxc_contracts::*;
use uuid::Uuid;

use crate::{
    api::ApiClient,
    catalog_ui::{
        CategorySelect, ConfirmDialog, ImageUrlField, PartnerDetail, ProductDetail, ProductEditor,
        WarehouseDetail, category_kind, category_name, optional, optional_uuid, parse_price_field,
    },
    layout::{MasterKind, Pagination},
};

#[component]
pub fn MasterDataPage(
    kind: MasterKind,
    user: CurrentUser,
    selected_category: Option<Uuid>,
    include_descendants: bool,
    catalog_revision: Signal<u64>,
    on_filter_change: EventHandler<(MasterKind, Option<Uuid>, bool)>,
    on_catalog_saved: EventHandler<()>,
    on_notice: EventHandler<String>,
) -> Element {
    let mut keyword = use_signal(String::new);
    let mut role = use_signal(String::new);
    let mut revision = use_signal(|| 0_u64);
    let mut products = use_signal(Vec::<ProductDto>::new);
    let mut warehouses = use_signal(Vec::<WarehouseDto>::new);
    let mut partners = use_signal(Vec::<PartnerDto>::new);
    let mut categories = use_signal(Vec::<CategoryDto>::new);
    let mut total = use_signal(|| 0_i64);
    let mut offset = use_signal(|| 0_i64);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut selected = use_signal(|| None::<Uuid>);
    let mut selected_product = use_signal(|| None::<ProductDto>);
    let mut editing = use_signal(|| false);
    let mut show_delete = use_signal(|| false);
    let mut delete_busy = use_signal(|| false);
    let mut delete_error = use_signal(|| None::<String>);

    use_effect(use_reactive((&kind,), move |(kind,)| {
        let _ = catalog_revision();
        let category_kind = category_kind(kind);
        spawn(async move {
            if let Ok(items) = ApiClient::new().categories(category_kind).await {
                categories.set(items);
            }
        });
    }));

    let mut previous_filter = use_signal(|| (kind, selected_category, include_descendants));

    // 共享的列表重新加载闭包：使用 peek 避免副作用式订阅，由各触发点显式调用
    let mut reload = move || {
        let keyword = keyword.peek().to_string();
        let offset_val = *offset.peek();
        let role = role.peek().to_string();
        loading.set(true);
        error.set(None);
        spawn(async move {
            let api = ApiClient::new();
            let result = match kind {
                MasterKind::Products => api
                    .products_filtered(
                        &keyword,
                        selected_category,
                        include_descendants,
                        20,
                        offset_val,
                    )
                    .await
                    .map(|page| {
                        total.set(page.total);
                        products.set(page.items);
                    }),
                MasterKind::Warehouses => api
                    .warehouses_filtered(
                        &keyword,
                        selected_category,
                        include_descendants,
                        20,
                        offset_val,
                    )
                    .await
                    .map(|page| {
                        total.set(page.total);
                        warehouses.set(page.items);
                    }),
                MasterKind::Partners => {
                    let roles = (!role.trim().is_empty()).then(|| vec![role.trim().to_string()]);
                    api.partners_filtered(
                        &keyword,
                        roles.as_deref(),
                        selected_category,
                        include_descendants,
                        20,
                        offset_val,
                    )
                    .await
                    .map(|page| {
                        total.set(page.total);
                        partners.set(page.items);
                    })
                }
            };
            if let Err(message) = result {
                error.set(Some(message));
            }
            loading.set(false);
        });
    };

    // use_effect 1: 筛选条件变化 → 重新加载
    use_effect(use_reactive(
        (&kind, &selected_category, &include_descendants),
        move |(kind, category_id, include_descendants)| {
            let next_filter = (kind, category_id, include_descendants);
            if *previous_filter.peek() != next_filter {
                previous_filter.set(next_filter);
                if *offset.peek() != 0 {
                    offset.set(0);
                }
            }
            reload();
        },
    ));

    // use_effect 2: revision bump → 强制刷新（保存成功 / 别名切换 / 删除后触发）
    // 首次渲染跳过，避免与 effect 1 重复请求
    let mut revision_effect_started = use_signal(|| false);
    use_effect(move || {
        let _ = revision();
        if !*revision_effect_started.peek() {
            revision_effect_started.set(true);
            return;
        }
        reload();
    });

    let saved = move |message: String| {
        show_form.set(false);
        offset.set(0);
        revision.set(revision() + 1);
        on_catalog_saved.call(());
        on_notice.call(message);
    };
    let title = match kind {
        MasterKind::Products => "商品",
        MasterKind::Warehouses => "仓库",
        MasterKind::Partners => "往来单位",
    };
    let confirm_delete = move |_| {
        let Some(id) = selected() else {
            return;
        };
        if delete_busy() {
            return;
        }
        delete_busy.set(true);
        delete_error.set(None);
        spawn(async move {
            let api = ApiClient::new();
            let result: Result<(), String> = match kind {
                MasterKind::Products => api.delete_product(id).await.map(|_| ()),
                MasterKind::Warehouses => api.delete_warehouse(id).await.map(|_| ()),
                MasterKind::Partners => api.delete_partner(id).await.map(|_| ()),
            };
            match result {
                Ok(_) => {
                    selected.set(None);
                    selected_product.set(None);
                    editing.set(false);
                    show_delete.set(false);
                    revision.set(revision() + 1);
                    on_notice.call(format!("{title}已删除（已停用）"));
                }
                Err(message) => delete_error.set(Some(message)),
            }
            delete_busy.set(false);
        });
    };
    let admin = user.is_admin();
    let selected_display_name = selected().and_then(|id| match kind {
        MasterKind::Products => selected_product()
            .filter(|item| item.id == id)
            .map(|item| item.display_name)
            .or_else(|| {
                products()
                    .iter()
                    .find(|item| item.id == id)
                    .map(|item| item.display_name.clone())
            }),
        MasterKind::Warehouses => warehouses()
            .iter()
            .find(|item| item.id == id)
            .map(|item| item.display_name.clone()),
        MasterKind::Partners => partners()
            .iter()
            .find(|item| item.id == id)
            .map(|item| item.display_name.clone()),
    });

    rsx! {
        div { class: "master-main",
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div {
                class: "master-content",
                section { class: "master-list",
                    div { class: "master-column-header master-list-header",
                        div { class: "master-column-heading",
                            h3 { "{title}列表" }
                            span { class: "muted", "共 {total()} 条，每页 20 条" }
                        }
                    }
                    div { class: "master-list-body",
                    div {
                        class: "toolbar master-list-toolbar",
                        input {
                            placeholder: match kind {
                                MasterKind::Products => "搜索商品名称、规格、编码、别名",
                                MasterKind::Warehouses => "搜索仓库名称、别名或编码",
                                MasterKind::Partners => "搜索往来单位名称、别名或编码",
                            },
                            value: "{keyword}",
                            oninput: move |event| { keyword.set(event.value()); offset.set(0); reload(); },
                        }
                        if kind == MasterKind::Partners {
                            select {
                                value: "{role}", onchange: move |event| { role.set(event.value()); offset.set(0); reload(); },
                                option { value: "", "全部角色" }
                                option { value: "supplier", "供应商" }
                                option { value: "customer", "客户" }
                            }
                        }
                        span { class: "filter-chip",
                            if let Some(id) = selected_category {
                                "分类：{category_name(&categories(), Some(id))}"
                            } else {
                                "全部分类"
                            }
                        }
                        label { class: "check-line",
                            input {
                                r#type: "checkbox",
                                checked: include_descendants,
                                onchange: move |event| {
                                    on_filter_change.call((kind, selected_category, event.checked()));
                                    offset.set(0);
                                },
                            }
                            "包含子分类"
                        }
                        if selected_category.is_some() {
                            button {
                                class: "ghost",
                                onclick: move |_| on_filter_change.call((kind, None, include_descendants)),
                                "清除分类筛选"
                            }
                        }
                    }
                    if loading() {
                        div { class: "loading", "正在加载…" }
                    } else {
                        match kind {
                            MasterKind::Products => rsx! {
                                div { class: "table-wrap", table {
                                    thead { tr { th { "名称" } th { "规格" } } }
                                    tbody {
                                        for item in products() {
                                            tr {
                                                key: "{item.id}",
                                                class: if selected() == Some(item.id) { "selected" } else { "" },
                                                onclick: {
                                                    let product = item.clone();
                                                    move |_| {
                                                        show_form.set(false);
                                                        editing.set(false);
                                                        selected.set(Some(product.id));
                                                        selected_product.set(Some(product.clone()));
                                                    }
                                                },
                                                td { strong { "{item.display_name}" } }
                                                td { {item.specification.clone().unwrap_or_else(|| "—".into())} }
                                            }
                                        }
                                    }
                                } }
                                if products().is_empty() { div { class: "empty", "暂无符合条件的商品。" } }
                            },
                            MasterKind::Warehouses => rsx! {
                                div { class: "table-wrap", table {
                                    thead { tr { th { "编码" } th { "名称" } th { "分类" } th { "地址" } th { "状态" } } }
                                    tbody {
                                        for item in warehouses() {
                                            tr {
                                                key: "{item.id}",
                                                class: if selected() == Some(item.id) { "selected" } else { "" },
                                                onclick: move |_| {
                                                    show_form.set(false);
                                                    editing.set(false);
                                                    selected.set(Some(item.id));
                                                },
                                                td { strong { "{item.code}" } }
                                                td { "{item.display_name}" }
                                                td { "{category_name(&categories(), item.category_id)}" }
                                                td { {item.address.clone().unwrap_or_else(|| "—".into())} }
                                                td { span { class: if item.active { "tag green" } else { "tag" }, if item.active { "启用" } else { "停用" } } }
                                            }
                                        }
                                    }
                                } }
                                if warehouses().is_empty() { div { class: "empty", "暂无符合条件的仓库。" } }
                            },
                            MasterKind::Partners => rsx! {
                                div { class: "table-wrap", table {
                                    thead { tr { th { "编码" } th { "名称" } th { "分类" } th { "角色" } th { "联系人" } th { "电话" } th { "状态" } } }
                                    tbody {
                                        for item in partners() {
                                            tr {
                                                key: "{item.id}",
                                                class: if selected() == Some(item.id) { "selected" } else { "" },
                                                onclick: move |_| {
                                                    show_form.set(false);
                                                    editing.set(false);
                                                    selected.set(Some(item.id));
                                                },
                                                td { strong { "{item.code}" } }
                                                td { "{item.display_name}" }
                                                td { "{category_name(&categories(), item.category_id)}" }
                                                td { "{role_names(&item.roles)}" }
                                                td { {item.contact_name.clone().unwrap_or_else(|| "—".into())} }
                                                td { {item.phone.clone().unwrap_or_else(|| "—".into())} }
                                                td { span { class: if item.active { "tag green" } else { "tag" }, if item.active { "启用" } else { "停用" } } }
                                            }
                                        }
                                    }
                                } }
                                if partners().is_empty() { div { class: "empty", "暂无符合条件的往来单位。" } }
                            },
                        }
                        Pagination { total: total(), offset: offset(), limit: 20, on_change: move |value| { offset.set(value); reload(); } }
                    }
                    }
                }
                aside { class: "master-detail",
                    div { class: "master-column-header master-detail-header",
                        h3 { "{title}详情" }
                        if admin {
                            div { class: "actions",
                                button {
                                    class: "primary",
                                    onclick: move |_| {
                                        selected.set(None);
                                        selected_product.set(None);
                                        editing.set(false);
                                        show_form.set(true);
                                    },
                                    "新增"
                                }
                                button {
                                    class: "ghost",
                                    disabled: selected().is_none(),
                                    onclick: move |_| {
                                        show_form.set(false);
                                        editing.set(true);
                                    },
                                    "修改"
                                }
                                button {
                                    class: "danger",
                                    disabled: selected().is_none(),
                                    onclick: move |_| {
                                        editing.set(false);
                                        delete_error.set(None);
                                        show_delete.set(true);
                                    },
                                    "删除"
                                }
                            }
                        }
                    }
                    if show_form() {
                        match kind {
                            MasterKind::Products => rsx! {
                                ProductForm {
                                    categories: categories(),
                                    on_saved: saved,
                                    on_cancel: move |_| show_form.set(false),
                                }
                            },
                            MasterKind::Warehouses => rsx! {
                                WarehouseForm {
                                    categories: categories(),
                                    on_saved: saved,
                                    on_cancel: move |_| show_form.set(false),
                                }
                            },
                            MasterKind::Partners => rsx! {
                                PartnerForm {
                                    categories: categories(),
                                    on_saved: saved,
                                    on_cancel: move |_| show_form.set(false),
                                }
                            },
                        }
                    } else if let Some(id) = selected() {
                        div { key: "detail-{id}",
                            match kind {
                                MasterKind::Products => rsx! {
                                    if let Some(initial_product) = selected_product() {
                                        if editing() {
                                            ProductEditor {
                                                item: initial_product,
                                                categories: categories(),
                                                on_close: move |_| editing.set(false),
                                                on_saved: move |saved| {
                                                    selected_product.set(Some(saved));
                                                    editing.set(false);
                                                    revision.set(revision() + 1);
                                                    on_notice.call("商品已更新".into());
                                                },
                                            }
                                        } else {
                                            ProductDetail {
                                                initial_product,
                                                categories: categories(),
                                                user: user.clone(),
                                                on_saved: move |message| { revision.set(revision() + 1); on_notice.call(message); },
                                                on_clear_notice: move || on_notice.call(String::new()),
                                                on_alias_changed: move || revision.set(revision() + 1),
                                            }
                                        }
                                    }
                                },
                                MasterKind::Warehouses => rsx! {
                                    WarehouseDetail {
                                        id, user: user.clone(), editing: editing(),
                                        on_edit_cancel: move |_| editing.set(false),
                                        on_saved: move |message| { editing.set(false); revision.set(revision() + 1); on_notice.call(message); },
                                    }
                                },
                                MasterKind::Partners => rsx! {
                                    PartnerDetail {
                                        id, user: user.clone(), editing: editing(),
                                        on_edit_cancel: move |_| editing.set(false),
                                        on_saved: move |message| { editing.set(false); revision.set(revision() + 1); on_notice.call(message); },
                                    }
                                },
                            }
                        }
                    } else {
                        div { class: "panel master-detail-empty",
                            div { class: "detail-empty-icon", "←" }
                            h3 { "{title}详情" }
                            p { class: "muted", "从左侧列表选择一条记录，在这里查看和维护详情。" }
                        }
                    }
                }
            }
        }
        if show_delete() {
            if let Some(display_name) = selected_display_name {
                ConfirmDialog {
                    title: format!("删除{title}“{display_name}”？"),
                    message: format!("删除采用软删除：{title}将停用，历史业务记录仍保留。确认删除该{title}吗？"),
                    confirm_label: "确认删除".to_string(),
                    busy: delete_busy(),
                    error: delete_error(),
                    on_cancel: move |_| show_delete.set(false),
                    on_confirm: confirm_delete,
                }
            }
        }
    }
}
fn role_names(roles: &[String]) -> String {
    roles
        .iter()
        .map(|role| {
            if role == "supplier" {
                "供应商"
            } else {
                "客户"
            }
        })
        .collect::<Vec<_>>()
        .join("、")
}

#[component]
fn ProductForm(
    categories: Vec<CategoryDto>,
    on_saved: EventHandler<String>,
    on_cancel: EventHandler<()>,
) -> Element {
    let mut name = use_signal(String::new);
    let mut specification = use_signal(String::new);
    let mut unit = use_signal(String::new);
    let image_url = use_signal(String::new);
    let mut category_id = use_signal(String::new);
    let mut purchase_price = use_signal(String::new);
    let mut sale_price = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);

    rsx! {
        form {
            class: "panel",
            onsubmit: move |event: Event<FormData>| {
                event.prevent_default();
                if name().trim().is_empty() {
                    error.set(Some("名称不能为空".into()));
                    return;
                }
                busy.set(true);
                let reference_purchase_price =
                    match parse_price_field("参考进价", &purchase_price()) {
                        Ok(value) => value,
                        Err(message) => {
                            error.set(Some(message));
                            busy.set(false);
                            return;
                        }
                    };
                let reference_sale_price = match parse_price_field("参考售价", &sale_price()) {
                    Ok(value) => value,
                    Err(message) => {
                        error.set(Some(message));
                        busy.set(false);
                        return;
                    }
                };
                let mut attributes = ProductAttributes::default();
                attributes.reference_purchase_price = reference_purchase_price;
                attributes.reference_sale_price = reference_sale_price;
                let request = CreateProductRequest {
                    sku: String::new(), name: name().trim().into(),
                    specification: optional(specification()), unit: unit().trim().into(),
                    image_url: optional(image_url()),
                    category_id: optional_uuid(&category_id()),
                    attributes,
                    create_shared_goods: true,
                };
                spawn(async move {
                    match ApiClient::new().create_product(request).await {
                        Ok(dto) => on_saved.call(format!(
                            "商品及共享物料、默认 SKU 已创建（{}），可继续在详情中维护条码、别名与多单位",
                            dto.sku
                        )),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            div { class: "form-header",
                h3 { "新增商品" }
                button { r#type: "button", class: "close-btn", onclick: move |_| on_cancel.call(()), "关闭" }
            }
            div { class: "product-edit-grid product-create-grid",
                label { class: "wide-field", "名称" input { value: "{name}", oninput: move |e| name.set(e.value()) } }
                label { class: "wide-field", "规格" input { value: "{specification}", oninput: move |e| specification.set(e.value()) } }
                label { "基准单位" input { class: "unit-input", value: "{unit}", placeholder: "件", oninput: move |e| unit.set(e.value()) } }
                label { "分类" CategorySelect { categories: categories.clone(), value: category_id(), on_change: move |id| category_id.set(id) } }
                label { "参考进价" input { class: "price-input", r#type: "text", inputmode: "decimal", placeholder: "0.00", value: "{purchase_price}", oninput: move |e| purchase_price.set(e.value()) } }
                label { "参考售价" input { class: "price-input", r#type: "text", inputmode: "decimal", placeholder: "0.00", value: "{sale_price}", oninput: move |e| sale_price.set(e.value()) } }
                ImageUrlField { value: image_url }
            }
            p { class: "muted", "保存时会在同一事务创建共享物料、换算率为 1 的默认 SKU 和旧商品载体；SKU 编码由系统按租户独立流水自动分配（10000000 起，永不回收）。箱、千克等辅助单位可在商品详情中维护，多规格 SKU 请使用“物料与 SKU”。" }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions",
                button { class: "primary", disabled: busy(), "保存商品" }
            }
        }
    }
}

#[component]
fn WarehouseForm(
    categories: Vec<CategoryDto>,
    on_saved: EventHandler<String>,
    on_cancel: EventHandler<()>,
) -> Element {
    let mut code = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut address = use_signal(String::new);
    let mut category_id = use_signal(String::new);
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
                    category_id: optional_uuid(&category_id()),
                    attributes: Default::default(),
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
                label { "分类" CategorySelect { categories: categories.clone(), value: category_id(), on_change: move |id| category_id.set(id) } }
                label { class: "span-2", "地址" input { value: "{address}", oninput: move |e| address.set(e.value()) } }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions",
                button { r#type: "button", class: "ghost", onclick: move |_| on_cancel.call(()), "取消" }
                button { class: "primary", "保存仓库" }
            }
        }
    }
}

#[component]
fn PartnerForm(
    categories: Vec<CategoryDto>,
    on_saved: EventHandler<String>,
    on_cancel: EventHandler<()>,
) -> Element {
    let mut supplier = use_signal(|| true);
    let mut customer = use_signal(|| false);
    let mut code = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut contact_name = use_signal(String::new);
    let mut phone = use_signal(String::new);
    let mut category_id = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);

    rsx! {
        form {
            class: "panel",
            onsubmit: move |event: Event<FormData>| {
                event.prevent_default();
                let mut roles = Vec::new();
                if supplier() { roles.push("supplier".into()); }
                if customer() { roles.push("customer".into()); }
                if roles.is_empty() { error.set(Some("至少选择一个角色".into())); return; }
                if code().trim().is_empty() || name().trim().is_empty() {
                    error.set(Some("编码和名称不能为空".into())); return;
                }
                let request = CreatePartnerRequest {
                    kind: if supplier() { "supplier" } else { "customer" }.into(),
                    roles: Some(roles), category_id: optional_uuid(&category_id()),
                    code: code().trim().into(), name: name().trim().into(),
                    contact_name: optional(contact_name()), phone: optional(phone()),
                    attributes: Default::default(),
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
                label { class: "check-line", input { r#type: "checkbox", checked: supplier(), onchange: move |e| supplier.set(e.checked()) } "供应商" }
                label { class: "check-line", input { r#type: "checkbox", checked: customer(), onchange: move |e| customer.set(e.checked()) } "客户" }
                label { "编码" input { value: "{code}", oninput: move |e| code.set(e.value()) } }
                label { "名称" input { value: "{name}", oninput: move |e| name.set(e.value()) } }
                label { "联系人" input { value: "{contact_name}", oninput: move |e| contact_name.set(e.value()) } }
                label { "电话" input { value: "{phone}", oninput: move |e| phone.set(e.value()) } }
                label { "分类" CategorySelect { categories: categories.clone(), value: category_id(), on_change: move |id| category_id.set(id) } }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions",
                button { r#type: "button", class: "ghost", onclick: move |_| on_cancel.call(()), "取消" }
                button { class: "primary", "保存往来单位" }
            }
        }
    }
}
