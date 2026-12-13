use dioxus::prelude::*;
use jxc_contracts::*;
use uuid::Uuid;

use crate::api::ApiClient;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StrategyTab {
    Purchase,
    Sales,
}

#[component]
pub fn PriceStrategyPage(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let mut tab = use_signal(|| StrategyTab::Purchase);
    let revision = use_signal(|| 0_u64);
    let admin = user.is_admin();
    let tabs = [
        (StrategyTab::Purchase, "进价策略"),
        (StrategyTab::Sales, "售价策略"),
    ];

    rsx! {
        div {
            div { class: "panel-header",
                div {
                    h3 { "价格策略" }
                    span { class: "muted", "按时间段约定供应商供货价或客户售价，修改操作仅管理员可用" }
                }
            }
            div { class: "tabs",
                for (value, label) in tabs {
                    button {
                        key: "{value:?}",
                        class: if tab() == value { "active" } else { "" },
                        onclick: move |_| tab.set(value),
                        "{label}"
                    }
                }
            }
            match tab() {
                StrategyTab::Purchase => rsx! { StrategyPanel { kind: "purchase", admin, revision, on_notice } },
                StrategyTab::Sales => rsx! { StrategyPanel { kind: "sales", admin, revision, on_notice } },
            }
        }
    }
}

#[component]
pub fn SkuPriceStrategiesPanel(
    product_id: Uuid,
    sku_id: Uuid,
    admin: bool,
    on_notice: EventHandler<String>,
) -> Element {
    let revision = use_signal(|| 0_u64);
    rsx! {
        section { class: "panel sku-price-panel",
            div { class: "panel-header", h3 { "参考价与价格策略" } }
            p { class: "muted", "参考进价/售价保存在旧商品资料；时间段协议价按当前 SKU 过滤。订单仍使用单据价格快照，不会自动读取价格策略。" }
            StrategyPanel { kind: "purchase", admin, revision, fixed_product_id: Some(product_id), fixed_sku_id: Some(sku_id), compact: true, on_notice }
            StrategyPanel { kind: "sales", admin, revision, fixed_product_id: Some(product_id), fixed_sku_id: Some(sku_id), compact: true, on_notice }
        }
    }
}

#[component]
fn StrategyPanel(
    kind: String,
    admin: bool,
    revision: Signal<u64>,
    #[props(default)] fixed_product_id: Option<Uuid>,
    #[props(default)] fixed_sku_id: Option<Uuid>,
    #[props(default)] compact: bool,
    on_notice: EventHandler<String>,
) -> Element {
    let mut strategies = use_signal(Vec::<PriceStrategyDto>::new);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut editing_id = use_signal(|| None::<String>);
    let kind_str = kind.clone();
    // 表单字段
    let mut form_product_id = use_signal(String::new);
    let mut form_partner_id = use_signal(String::new);
    let mut form_price = use_signal(String::new);
    let mut form_from = use_signal(String::new);
    let mut form_to = use_signal(String::new);
    let mut form_remark = use_signal(String::new);
    let mut form_active = use_signal(|| true);
    let mut products = use_signal(Vec::<ProductDto>::new);
    let mut partners = use_signal(Vec::<PartnerDto>::new);

    use_effect(move || {
        let _ = revision();
        let kind_val = kind.clone();
        loading.set(true);
        error.set(None);
        spawn(async move {
            match ApiClient::new()
                .price_strategies_for_sku(Some(kind_val), fixed_sku_id)
                .await
            {
                Ok(list) => strategies.set(list),
                Err(message) => {
                    strategies.set(Vec::new());
                    error.set(Some(message));
                }
            }
            // 加载商品和往来单位下拉数据
            if fixed_product_id.is_none()
                && let Ok(page) = ApiClient::new().products("").await
            {
                products.set(page.items);
            }
            if let Ok(page) = ApiClient::new().partners("").await {
                partners.set(page.items);
            }
            loading.set(false);
        });
    });

    rsx! {
        div { class: "master-content",
            div { class: "master-toolbar",
                button {
                    class: "primary",
                    disabled: if admin { "false" } else { "true" },
                    onclick: move |_| show_form.set(!show_form()),
                    if show_form() { "收起" } else { "新增策略" }
                }
            }
            if let Some(err) = error() {
                div { class: "alert alert-error", "{err}" }
            }
            if show_form() && admin {
                div { class: "form-panel",
                    div { class: "form-header",
                        h4 {
                            if editing_id().is_some() {
                                if kind_str == "purchase" { "编辑进价策略" } else { "编辑售价策略" }
                            } else {
                                if kind_str == "purchase" { "新增进价策略" } else { "新增售价策略" }
                            }
                        }
                        button { class: "close-btn", onclick: move |_| { show_form.set(false); editing_id.set(None); } , "关闭" }
                    }
                    div { class: "form-grid",
                        if fixed_product_id.is_none() {
                            div { class: "form-field",
                                label { "商品" }
                                select {
                                    value: "{form_product_id}",
                                    onchange: move |e| form_product_id.set(e.value()),
                                    option { value: "", "请选择商品" }
                                    for p in products().iter() {
                                        option { value: "{p.id}", "{p.name}" }
                                    }
                                }
                            }
                        }
                        div { class: "form-field",
                            label { "往来单位（可选）" }
                            select {
                                value: "{form_partner_id}",
                                onchange: move |e| form_partner_id.set(e.value()),
                                option { value: "", "全部" }
                                for p in partners().iter() {
                                    option { value: "{p.id}", "{p.name}" }
                                }
                            }
                        }
                        div { class: "form-field",
                            label { "价格" }
                            input {
                                r#type: "text",
                                value: "{form_price}",
                                oninput: move |e| form_price.set(e.value()),
                                placeholder: "0.00"
                            }
                        }
                        div { class: "form-field",
                            label { "生效起始" }
                            input {
                                r#type: "date",
                                value: "{form_from}",
                                oninput: move |e| form_from.set(e.value()),
                            }
                        }
                        div { class: "form-field",
                            label { "生效结束（可选）" }
                            input {
                                r#type: "date",
                                value: "{form_to}",
                                oninput: move |e| form_to.set(e.value()),
                            }
                        }
                        div { class: "form-field",
                            label { "备注" }
                            input {
                                r#type: "text",
                                value: "{form_remark}",
                                oninput: move |e| form_remark.set(e.value()),
                                placeholder: "可选"
                            }
                        }
                    }
                    div { class: "form-actions",
                        button {
                            class: "primary",
                            onclick: move |_| {
                                let price = form_price();
                                let from = form_from();
                                if price.is_empty() || from.is_empty() {
                                    error.set(Some("价格和生效起始日期不能为空".into()));
                                    return;
                                }
                                let ed_id = editing_id();
                                let to = form_to();
                                let remark = form_remark();
                                let active = form_active();
                                let kind = kind_str.clone();
                                spawn(async move {
                                    let result = if let Some(id) = ed_id {
                                        let request = UpdatePriceStrategyRequest {
                                            price,
                                            effective_from: format!("{from}T00:00:00"),
                                            effective_to: if to.is_empty() { None } else { Some(to) },
                                            remark: if remark.is_empty() { None } else { Some(remark) },
                                            active,
                                        };
                                        ApiClient::new().update_price_strategy(id, request).await.map(|_| ())
                                    } else {
                                        let product_id = fixed_product_id
                                            .map(|id| id.to_string())
                                            .unwrap_or_else(|| form_product_id());
                                        if product_id.is_empty() {
                                            error.set(Some("请选择商品".into()));
                                            return;
                                        }
                                        let request = CreatePriceStrategyRequest {
                                            kind,
                                            product_id,
                                            partner_id: if form_partner_id().is_empty() { None } else { Some(form_partner_id()) },
                                            partner_role: None,
                                            price,
                                            effective_from: format!("{from}T00:00:00"),
                                            effective_to: if to.is_empty() { None } else { Some(to) },
                                            remark: if remark.is_empty() { None } else { Some(remark) },
                                        };
                                        ApiClient::new().create_price_strategy(request).await.map(|_| ())
                                    };
                                    match result {
                                        Ok(_) => {
                                            show_form.set(false);
                                            editing_id.set(None);
                                            form_product_id.set(String::new());
                                            form_partner_id.set(String::new());
                                            form_price.set(String::new());
                                            form_from.set(String::new());
                                            form_to.set(String::new());
                                            form_remark.set(String::new());
                                            form_active.set(true);
                                            error.set(None);
                                            revision.set(revision() + 1);
                                            on_notice("价格策略已保存".into());
                                        }
                                        Err(message) => error.set(Some(message)),
                                    }
                                });
                            },
                            "保存策略"
                        }
                    }
                }
            }
            if loading() {
                div { class: "muted", "加载中..." }
            } else if strategies().is_empty() {
                div { class: "muted", "暂无价格策略，点击「新增策略」创建" }
            } else {
                table { class: if compact { "data-table compact-table" } else { "data-table" },
                    thead {
                        tr {
                            th { "商品" }
                            th { "SKU" }
                            th { "往来单位" }
                            th { "价格" }
                            th { "生效起始" }
                            th { "生效结束" }
                            th { "状态" }
                            th { "备注" }
                            th { "操作" }
                        }
                    }
                    tbody {
                        for s in strategies().iter() {
                            tr {
                                td { "{s.product_name.clone().unwrap_or_default()}" }
                                td {
                                    class: "muted",
                                    "{s.product_sku.clone().unwrap_or_default()}"
                                    if let Some(sku_id) = &s.sku_id {
                                        div { class: "muted", title: "{sku_id}", "新 SKU：{&sku_id[..8]}" }
                                    } else {
                                        div { class: "muted", "未绑定新 SKU" }
                                    }
                                }
                                td { "{s.partner_name.clone().unwrap_or_else(|| \"全部\".into())}" }
                                td { "{s.price}" }
                                td { "{s.effective_from}" }
                                td { "{s.effective_to.clone().unwrap_or_else(|| \"长期\".into())}" }
                                td {
                                    if s.active {
                                        span { class: "tag tag-success", "生效中" }
                                    } else {
                                        span { class: "tag", "已停用" }
                                    }
                                }
                                td { class: "muted", "{s.remark.clone().unwrap_or_default()}" }
                                td {
                                    if admin {
                                        button {
                                            class: "ghost",
                                            onclick: {
                                                let strategy = s.clone();
                                                move |_| {
                                                    editing_id.set(Some(strategy.id.clone()));
                                                    form_price.set(strategy.price.clone());
                                                    form_from.set(strategy.effective_from.clone());
                                                    form_to.set(strategy.effective_to.clone().unwrap_or_default());
                                                    form_remark.set(strategy.remark.clone().unwrap_or_default());
                                                    form_active.set(strategy.active);
                                                    show_form.set(true);
                                                }
                                            },
                                            "编辑"
                                        }
                                        button {
                                            class: "danger",
                                            onclick: {
                                                let id = s.id.clone();
                                                move |_| {
                                                    let id_clone = id.clone();
                                                    spawn(async move {
                                                        match ApiClient::new().delete_price_strategy(id_clone).await {
                                                            Ok(_) => {
                                                                revision.set(revision() + 1);
                                                                on_notice("价格策略已删除".into());
                                                            }
                                                            Err(message) => error.set(Some(message)),
                                                        }
                                                    });
                                                }
                                            },
                                            "删除"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
