use dioxus::prelude::*;
use jxc_contracts::*;
use uuid::Uuid;

use crate::{
    api::ApiClient,
    catalog_ui::{
        CategorySelect, ConfirmDialog, ImageUrlField, NamingPanel, ProductBarcodesPanel, optional,
        optional_uuid, parse_price_field,
    },
    price_strategy_ui::SkuPriceStrategiesPanel,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MasterTab {
    Basic,
    Aliases,
    Barcodes,
    Partners,
    Prices,
}

#[component]
pub fn SkuMasterDialog(
    goods: GoodsDto,
    sku: SkuDto,
    user: CurrentUser,
    on_close: EventHandler<()>,
    on_notice: EventHandler<String>,
) -> Element {
    let mut tab = use_signal(|| MasterTab::Basic);
    let mut legacy = use_signal(|| None::<SkuLegacyProductDto>);
    let mut product = use_signal(|| None::<ProductDto>);
    let mut partners = use_signal(Vec::<PartnerDto>::new);
    let mut categories = use_signal(Vec::<CategoryDto>::new);
    let mut revision = use_signal(|| 0_u64);
    let mut ensuring = use_signal(|| false);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let sku_id = sku.id;
    let can_write =
        user.can_manage_purchase() || user.can_manage_sales() || user.can_manage_inventory();

    let mut load = move || {
        loading.set(true);
        spawn(async move {
            let api = ApiClient::new();
            match api.sku_legacy_product(sku_id).await {
                Ok(value) => {
                    if let Some(product_id) = value.product_id {
                        match api.product(product_id).await {
                            Ok(full) => product.set(Some(full)),
                            Err(message) => error.set(Some(message)),
                        }
                    }
                    legacy.set(Some(value));
                }
                Err(message) => error.set(Some(message)),
            }
            if let Ok(page) = api.partners("").await {
                partners.set(page.items);
            }
            if let Ok(items) = api.categories("product").await {
                categories.set(items);
            }
            loading.set(false);
        });
    };
    use_effect(move || {
        let _ = revision();
        load();
    });

    let ensure_product = move |_| {
        if ensuring() {
            return;
        }
        ensuring.set(true);
        error.set(None);
        spawn(async move {
            match ApiClient::new().ensure_sku_legacy_product(sku_id).await {
                Ok(value) => {
                    legacy.set(Some(value));
                    revision.set(revision() + 1);
                    on_notice.call("已建立旧商品资料载体，可维护别名、条码和往来关系".into());
                }
                Err(message) => error.set(Some(message)),
            }
            ensuring.set(false);
        });
    };

    let product_id = product().map(|item| item.id);
    rsx! {
        div { class: "modal-backdrop", role: "dialog", aria_modal: "true", aria_label: "SKU 主数据",
            section { class: "panel sku-master-dialog",
                div { class: "form-header",
                    div {
                        h3 { "SKU 资料 · {sku.sku_code}" }
                        span { class: "muted", "{goods.goods_code} · {goods.name} · {sku.package_spec.clone().unwrap_or_default()}" }
                    }
                    button { class: "close-btn", onclick: move |_| on_close.call(()), "关闭" }
                }
                div { class: "tabs",
                    for (value, label) in [
                        (MasterTab::Basic, "图片与参考价"),
                        (MasterTab::Aliases, "别名"),
                        (MasterTab::Barcodes, "条码"),
                        (MasterTab::Partners, "往来关系"),
                        (MasterTab::Prices, "价格策略"),
                    ] {
                        button { class: if tab() == value { "active" } else { "" }, onclick: move |_| tab.set(value), "{label}" }
                    }
                }
                if let Some(message) = error() { div { class: "alert error", "{message}" } }
                if loading() {
                    p { class: "muted", "正在加载 SKU 资料…" }
                } else if product_id.is_none() && tab() != MasterTab::Basic {
                    div { class: "empty master-bridge-empty",
                        p { "该 SKU 尚未建立旧商品资料载体。" }
                        p { class: "muted", "别名、旧条码、往来单位商品编码和参考价仍复用旧商品表；建立载体不会改变 SKU 编码或历史单据。若 SKU 编码与已有旧商品冲突，请到“商品关联”人工绑定。" }
                        if can_write {
                            button { class: "primary", disabled: ensuring(), onclick: ensure_product, if ensuring() { "建立中…" } else { "建立旧商品资料载体" } }
                        }
                    }
                } else {
                    match tab() {
                        MasterTab::Basic => rsx! {
                            if let Some(item) = product() {
                                SkuLegacyProductEditor {
                                    item,
                                    categories: categories(),
                                    admin: user.is_admin(),
                                    on_saved: move |saved| {
                                        product.set(Some(saved));
                                        on_notice.call("SKU 图片与参考价已保存".into());
                                    },
                                }
                            } else {
                                div { class: "empty",
                                    p { "图片和参考价需要旧商品资料载体。" }
                                    if can_write { button { class: "primary", onclick: ensure_product, "建立载体并维护" } }
                                }
                            }
                        },
                        MasterTab::Aliases => rsx! {
                            if let (Some(pid), Some(legacy)) = (product_id, legacy()) {
                                NamingPanel {
                                    owner: "products",
                                    id: pid,
                                    alias_type: "name",
                                    display_name: product().map(|item| item.display_name).unwrap_or_else(|| goods.name.clone()),
                                    display_sort_order: product().and_then(|item| item.display_alias_sort_order),
                                    revision,
                                    admin: user.is_admin(),
                                    aggregate_goods_id: Some(goods.id),
                                    current_product_id: Some(pid),
                                    on_alias_changed: move |_| revision.set(revision() + 1),
                                }
                                NamingPanel {
                                    owner: "products",
                                    id: pid,
                                    alias_type: "code",
                                    display_name: String::new(),
                                    display_sort_order: None,
                                    revision,
                                    admin: user.is_admin(),
                                    aggregate_goods_id: Some(goods.id),
                                    current_product_id: Some(pid),
                                    on_alias_changed: move |_| revision.set(revision() + 1),
                                }
                                p { class: "muted", "当前旧商品：{legacy.product_code.clone().unwrap_or_default()}。同物料其他旧商品的别名仅供查看，避免跨商品误改。" }
                            }
                        },
                        MasterTab::Barcodes => rsx! {
                            if let Some(pid) = product_id {
                                ProductBarcodesPanel { product_id: pid, revision, admin: user.is_admin(), sku_id: Some(sku_id) }
                            }
                        },
                        MasterTab::Partners => rsx! {
                            if let Some(pid) = product_id {
                                SkuPartnerLinks { product_id: pid, partners: partners(), revision, admin: user.is_admin(), on_notice }
                            }
                        },
                        MasterTab::Prices => rsx! {
                            if !user.is_admin() {
                                p { class: "muted", "价格策略仅管理员可查看和维护。" }
                            } else if let Some(pid) = product_id {
                                SkuPriceStrategiesPanel { product_id: pid, sku_id, admin: true, on_notice }
                            }
                        },
                    }
                }
            }
        }
    }
}

#[component]
fn SkuLegacyProductEditor(
    item: ProductDto,
    categories: Vec<CategoryDto>,
    admin: bool,
    on_saved: EventHandler<ProductDto>,
) -> Element {
    let image_url = use_signal(|| item.image_url.clone().unwrap_or_default());
    let mut purchase_price = use_signal(|| {
        item.attributes
            .reference_purchase_price
            .map(|value| value.normalize().to_string())
            .unwrap_or_default()
    });
    let mut sale_price = use_signal(|| {
        item.attributes
            .reference_sale_price
            .map(|value| value.normalize().to_string())
            .unwrap_or_default()
    });
    let mut specification = use_signal(|| item.specification.clone().unwrap_or_default());
    let mut category_id = use_signal(|| {
        item.category_id
            .map(|id| id.to_string())
            .unwrap_or_default()
    });
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let product_id = item.id;

    rsx! {
        form { class: "sku-legacy-editor",
            onsubmit: move |event| {
                event.prevent_default();
                let purchase = match parse_price_field("参考进价", &purchase_price()) {
                    Ok(value) => value,
                    Err(message) => { error.set(Some(message)); return; }
                };
                let sale = match parse_price_field("参考售价", &sale_price()) {
                    Ok(value) => value,
                    Err(message) => { error.set(Some(message)); return; }
                };
                let mut attributes = item.attributes.clone();
                attributes.reference_purchase_price = purchase;
                attributes.reference_sale_price = sale;
                let request = UpdateProductRequest {
                    name: item.name.clone(),
                    specification: optional(specification()),
                    unit: item.unit.clone(),
                    active: item.active,
                    image_url: optional(image_url()),
                    category_id: optional_uuid(&category_id()),
                    attributes: Some(attributes),
                };
                busy.set(true);
                spawn(async move {
                    match ApiClient::new().update_product(product_id, request).await {
                        Ok(saved) => on_saved.call(saved),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            fieldset { class: "form-grid", disabled: !admin,
                label { "商品规格" input { value: "{specification}", oninput: move |event| specification.set(event.value()) } }
                label { "分类" CategorySelect { categories, value: category_id(), on_change: move |id| category_id.set(id) } }
                label { "参考进价" input { r#type: "text", inputmode: "decimal", value: "{purchase_price}", oninput: move |event| purchase_price.set(event.value()) } }
                label { "参考售价" input { r#type: "text", inputmode: "decimal", value: "{sale_price}", oninput: move |event| sale_price.set(event.value()) } }
                ImageUrlField { value: image_url, disabled: !admin }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            if admin {
                div { class: "form-actions", button { class: "primary", disabled: busy(), if busy() { "保存中…" } else { "保存图片与参考价" } } }
            } else {
                p { class: "muted", "图片、规格、分类和参考价仅管理员可修改；当前为只读查看。" }
            }
        }
    }
}

#[component]
fn SkuPartnerLinks(
    product_id: Uuid,
    partners: Vec<PartnerDto>,
    revision: Signal<u64>,
    admin: bool,
    on_notice: EventHandler<String>,
) -> Element {
    let mut links = use_signal(Vec::<ProductPartnerLinkDto>::new);
    let mut role = use_signal(|| "supplier".to_string());
    let mut editing = use_signal(|| None::<Option<ProductPartnerLinkDto>>);
    let mut deleting = use_signal(|| None::<ProductPartnerLinkDto>);
    let mut delete_busy = use_signal(|| false);
    let mut delete_error = use_signal(|| None::<String>);
    let mut error = use_signal(|| None::<String>);

    use_effect(move || {
        let _ = revision();
        spawn(async move {
            match ApiClient::new()
                .product_partner_links(product_id, None)
                .await
            {
                Ok(page) => links.set(page.items),
                Err(message) => error.set(Some(message)),
            }
        });
    });

    rsx! {
        section { class: "panel sku-partner-panel",
            div { class: "panel-header", h3 { "往来单位商品名称与编码" } if admin { button { class: "primary", onclick: move |_| editing.set(Some(None)), "新增关系" } } }
            div { class: "tabs",
                button { class: if role() == "supplier" { "active" } else { "" }, onclick: move |_| role.set("supplier".into()), "供应商" }
                button { class: if role() == "customer" { "active" } else { "" }, onclick: move |_| role.set("customer".into()), "客户" }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "table-wrap", table { class: "data-table",
                thead { tr { th { "往来单位" } th { "专属名称" } th { "专属编码" } th { "状态" } th { "操作" } } }
                tbody {
                    for link in links().into_iter().filter(|link| link.partner_role == role()) {
                        tr { key: "{link.id}",
                            td { {partner_label(&partners, link.partner_id, &link.partner_role)} }
                            td { "{link.product_name.clone().unwrap_or_default()}" }
                            td { "{link.product_code.clone().unwrap_or_default()}" }
                            td { if link.active { "启用" } else { "停用" } }
                            td { if admin { div { class: "actions",
                                button { class: "ghost", onclick: { let value = link.clone(); move |_| editing.set(Some(Some(value.clone()))) }, "编辑" }
                                button { class: "danger", onclick: { let value = link.clone(); move |_| deleting.set(Some(value.clone())) }, "删除" }
                            } } }
                        }
                    }
                }
            } }
            p { class: "muted", "往来关系按物料共享；新增关系写入当前旧商品，同物料其他旧商品的关系也会显示。订单取价仍使用单据快照，不自动读取价格策略。" }
        }
        if let Some(value) = editing() {
            SkuPartnerLinkEditor {
                product_id,
                value,
                partners,
                on_close: move |_| editing.set(None),
                on_saved: move |message| { editing.set(None); revision.set(revision() + 1); on_notice.call(message); },
            }
        }
        if let Some(link) = deleting() {
            ConfirmDialog {
                title: "删除往来单位商品编码".to_string(),
                message: "确认物理删除该往来单位商品名称/编码关系？历史单据中的名称和编码快照不受影响。".to_string(),
                confirm_label: "确认删除".to_string(),
                busy: delete_busy(),
                error: delete_error(),
                on_cancel: move |_| { deleting.set(None); delete_error.set(None); },
                on_confirm: move |_| {
                    let id = link.id;
                    delete_busy.set(true);
                    delete_error.set(None);
                    spawn(async move {
                        match ApiClient::new().delete_product_partner_link(id).await {
                            Ok(()) => {
                                deleting.set(None);
                                revision.set(revision() + 1);
                                on_notice.call("往来关系已删除".into());
                            }
                            Err(message) => delete_error.set(Some(message)),
                        }
                        delete_busy.set(false);
                    });
                },
            }
        }
    }
}

#[component]
fn SkuPartnerLinkEditor(
    product_id: Uuid,
    value: Option<ProductPartnerLinkDto>,
    partners: Vec<PartnerDto>,
    on_close: EventHandler<()>,
    on_saved: EventHandler<String>,
) -> Element {
    let link_id = value.as_ref().map(|item| item.id);
    // 编辑其他旧商品的共享关系时必须保留其原 product_id；新增才挂到当前商品。
    let linked_product_id = value
        .as_ref()
        .map(|item| item.product_id)
        .unwrap_or(product_id);
    let mut partner_id = use_signal(|| {
        value
            .as_ref()
            .and_then(|item| item.partner_id)
            .map(|id| id.to_string())
            .unwrap_or_default()
    });
    let mut role = use_signal(|| {
        value
            .as_ref()
            .map(|item| item.partner_role.clone())
            .unwrap_or_else(|| "supplier".into())
    });
    let mut product_name = use_signal(|| {
        value
            .as_ref()
            .and_then(|item| item.product_name.clone())
            .unwrap_or_default()
    });
    let mut product_code = use_signal(|| {
        value
            .as_ref()
            .and_then(|item| item.product_code.clone())
            .unwrap_or_default()
    });
    let mut active = use_signal(|| value.as_ref().map(|item| item.active).unwrap_or(true));
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);

    rsx! {
        div { class: "modal-backdrop nested-modal", role: "dialog", aria_modal: "true", aria_label: "往来商品编码",
            section { class: "panel category-editor",
                div { class: "form-header", h3 { if link_id.is_some() { "编辑往来关系" } else { "新增往来关系" } } button { class: "close-btn", onclick: move |_| on_close.call(()), "关闭" } }
                form { onsubmit: move |event| {
                    event.prevent_default();
                    let request = UpdateProductPartnerLinkRequest {
                        product_id: linked_product_id,
                        partner_id: optional_uuid(&partner_id()),
                        partner_role: role(),
                        product_name: optional(product_name()),
                        product_code: optional(product_code()),
                        active: active(),
                    };
                    busy.set(true);
                    spawn(async move {
                        let api = ApiClient::new();
                        let result = if let Some(id) = link_id {
                            api.update_product_partner_link(id, request).await
                        } else {
                            api.create_product_partner_link(CreateProductPartnerLinkRequest {
                                product_id: request.product_id,
                                partner_id: request.partner_id,
                                partner_role: request.partner_role,
                                product_name: request.product_name,
                                product_code: request.product_code,
                            }).await
                        };
                        match result {
                            Ok(_) => on_saved.call("往来关系已保存".into()),
                            Err(message) => error.set(Some(message)),
                        }
                        busy.set(false);
                    });
                },
                    div { class: "form-grid",
                        label { "关系角色" select { disabled: link_id.is_some(), value: "{role()}", onchange: move |event| role.set(event.value()), option { value: "supplier", "供应商" } option { value: "customer", "客户" } } }
                        label { "往来单位（留空表示该角色全部单位）" select { disabled: link_id.is_some(), value: "{partner_id()}", onchange: move |event| partner_id.set(event.value()),
                            option { value: "", "全部该角色往来单位" }
                            for partner in partners.iter().filter(|item| item.roles.iter().any(|r| r == &role())) {
                                option { value: "{partner.id}", "{partner.display_name}（{partner.code}）" }
                            }
                        } }
                        label { "对方商品名称" input { value: "{product_name}", oninput: move |event| product_name.set(event.value()) } }
                        label { "对方商品编码" input { value: "{product_code}", oninput: move |event| product_code.set(event.value()) } }
                        label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用" }
                    }
                    if let Some(message) = error() { div { class: "alert error", "{message}" } }
                    div { class: "form-actions", button { type: "button", class: "secondary", onclick: move |_| on_close.call(()), "取消" } button { class: "primary", disabled: busy(), "保存" } }
                }
            }
        }
    }
}

fn partner_label(partners: &[PartnerDto], id: Option<Uuid>, role: &str) -> String {
    match id.and_then(|id| partners.iter().find(|item| item.id == id)) {
        Some(partner) => partner.display_name.clone(),
        None if id.is_none() => format!("全部{role}往来单位"),
        None => id
            .map(|value| value.to_string())
            .unwrap_or_else(|| "未知单位".into()),
    }
}
