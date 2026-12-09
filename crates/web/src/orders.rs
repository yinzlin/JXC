use std::collections::HashMap;

use dioxus::prelude::*;
use jxc_contracts::*;
use rust_decimal::Decimal;
use serde_json::json;
use uuid::Uuid;

use crate::{
    api::ApiClient,
    app::short_id,
    layout::{OrderKind, Pagination},
};

#[component]
pub fn OrdersPage(kind: OrderKind, user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let revision = use_signal(|| 0_u64);
    let mut purchases = use_signal(Vec::<PurchaseOrderDto>::new);
    let mut sales = use_signal(Vec::<SalesOrderDto>::new);
    let mut products = use_signal(Vec::<ProductDto>::new);
    let mut warehouses = use_signal(Vec::<WarehouseDto>::new);
    let mut partners = use_signal(Vec::<PartnerDto>::new);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut selected = use_signal(|| None::<Uuid>);
    let mut offset = use_signal(|| 0_i64);
    let mut total = use_signal(|| 0_i64);

    use_effect(move || {
        let _ = revision();
        let offset = offset();
        loading.set(true);
        error.set(None);
        spawn(async move {
            let api = ApiClient::new();
            let result = match kind {
                OrderKind::Purchase => api.purchase_orders_page(20, offset).await.map(|page| {
                    total.set(page.total);
                    purchases.set(page.items)
                }),
                OrderKind::Sales => api.sales_orders_page(20, offset).await.map(|page| {
                    total.set(page.total);
                    sales.set(page.items)
                }),
            };
            if let Err(message) = result {
                error.set(Some(message));
                loading.set(false);
                return;
            }
            if let Err(message) = api.products("").await.map(|page| products.set(page.items)) {
                error.set(Some(message));
            }
            if let Ok(page) = api.warehouses("").await {
                warehouses.set(page.items);
            }
            if let Ok(page) = api.partners("").await {
                partners.set(page.items);
            }
            loading.set(false);
        });
    });

    let can_create = match kind {
        OrderKind::Purchase => user.can_manage_purchase(),
        OrderKind::Sales => user.can_manage_sales(),
    };
    let title = match kind {
        OrderKind::Purchase => "采购单",
        OrderKind::Sales => "销售单",
    };

    if let Some(id) = selected() {
        return match kind {
            OrderKind::Purchase => {
                rsx! { PurchaseDetail { id, user: user.clone(), on_notice, on_back: move |_| selected.set(None) } }
            }
            OrderKind::Sales => {
                rsx! { SalesDetail { id, user: user.clone(), on_notice, on_back: move |_| selected.set(None) } }
            }
        };
    }

    rsx! {
        div { class: "panel-header",
            div { h3 { "{title}列表" } }
            if can_create {
                button { class: "primary", onclick: move |_| show_form.set(true), "新建{title}" }
            }
        }
        if show_form() {
            OrderForm {
                kind,
                products: products(),
                warehouses: warehouses(),
                partners: partners(),
                on_created: move |id| {
                    show_form.set(false);
                    selected.set(Some(id));
                    on_notice.call(format!("{title}已创建"));
                },
            }
        }
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        if loading() {
            div { class: "panel loading", "正在加载…" }
        } else {
            div {
            match kind {
                OrderKind::Purchase => rsx! {
                    div { class: "table-wrap",
                        table {
                            thead { tr { th { "单号" } th { "供应商" } th { "仓库" } th { "金额" } th { "状态" } th { "创建时间" } th { "操作" } } }
                            tbody {
                                for order in purchases() {
                                    tr { key: "{order.id}",
                                        td { strong { "{order.order_no}" } }
                                        td { "{order.supplier_display_name.clone().unwrap_or_else(|| short_id(order.supplier_id))}" }
                                        td { "{order.warehouse_display_name.clone().unwrap_or_else(|| short_id(order.warehouse_id))}" }
                                        td { "¥{order.total_amount}" }
                                        td { span { class: status_class(&order.status), {status_label(&order.status)} } }
                                        td { {order.created_at.format("%Y-%m-%d %H:%M").to_string()} }
                                        td { button { class: "secondary", onclick: move |_| selected.set(Some(order.id)), "详情" } }
                                    }
                                }
                            }
                        }
                        if purchases().is_empty() { div { class: "empty", "暂无采购单。" } }
                    }
                },
                OrderKind::Sales => rsx! {
                    div { class: "table-wrap",
                        table {
                            thead { tr { th { "单号" } th { "客户" } th { "仓库" } th { "金额" } th { "状态" } th { "创建时间" } th { "操作" } } }
                            tbody {
                                for order in sales() {
                                    tr { key: "{order.id}",
                                        td { strong { "{order.order_no}" } }
                                        td { "{order.customer_display_name.clone().unwrap_or_else(|| short_id(order.customer_id))}" }
                                        td { "{order.warehouse_display_name.clone().unwrap_or_else(|| short_id(order.warehouse_id))}" }
                                        td { "¥{order.total_amount}" }
                                        td { span { class: status_class(&order.status), {status_label(&order.status)} } }
                                        td { {order.created_at.format("%Y-%m-%d %H:%M").to_string()} }
                                        td { button { class: "secondary", onclick: move |_| selected.set(Some(order.id)), "详情" } }
                                    }
                                }
                            }
                        }
                        if sales().is_empty() { div { class: "empty", "暂无销售单。" } }
                    }
                },
            }
            Pagination { total: total(), offset: offset(), limit: 20, on_change: move |value| offset.set(value) }
            }
        }
    }
}

#[component]
fn OrderForm(
    kind: OrderKind,
    products: Vec<ProductDto>,
    warehouses: Vec<WarehouseDto>,
    partners: Vec<PartnerDto>,
    on_created: EventHandler<Uuid>,
) -> Element {
    let mut partner_id = use_signal(String::new);
    let mut warehouse_id = use_signal(String::new);
    let mut product_id = use_signal(String::new);
    let mut quantity = use_signal(|| "1".to_string());
    let mut unit_price = use_signal(|| "0".to_string());
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut units = use_signal(Vec::<ProductUnitDto>::new);
    let mut links = use_signal(Vec::<ProductPartnerLinkDto>::new);
    let mut unit_id = use_signal(String::new);
    let is_purchase = kind == OrderKind::Purchase;
    let partner_options: Vec<_> = partners
        .into_iter()
        .filter(|item| {
            item.active
                && if is_purchase {
                    item.roles.iter().any(|role| role == "supplier")
                } else {
                    item.roles.iter().any(|role| role == "customer")
                }
        })
        .collect();

    use_effect(move || {
        let product_id = product_id();
        let partner_id = partner_id();
        units.set(Vec::new());
        links.set(Vec::new());
        unit_id.set(String::new());
        if product_id.is_empty() {
            return;
        }
        spawn(async move {
            let api = ApiClient::new();
            let Ok(product_id) = product_id.parse::<Uuid>() else {
                return;
            };
            if let Ok(items) = api.product_units(product_id).await {
                if let Some(base) = items.iter().find(|unit| unit.is_base) {
                    unit_id.set(base.id.to_string());
                }
                units.set(items);
            }
            if let Ok(partner_id) = partner_id.parse::<Uuid>() {
                let role = if is_purchase {
                    Some("supplier")
                } else {
                    Some("customer")
                };
                if let Ok(page) = api.product_partner_links(product_id, role).await {
                    let mut matched: Vec<_> = page
                        .items
                        .into_iter()
                        .filter(|link| {
                            link.active
                                && (link.partner_id == Some(partner_id)
                                    || link.partner_id.is_none())
                        })
                        .collect();
                    // 具体往来单位的别名优先于角色级别名
                    matched.sort_by_key(|link| link.partner_id.is_none());
                    links.set(matched);
                }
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
    let relation = links().first().cloned();
    let unit_label = selected_unit
        .as_ref()
        .map(|unit| unit.name.clone())
        .unwrap_or_default();
    let factor_label = selected_unit
        .as_ref()
        .map(|unit| unit.factor_to_base.to_string())
        .unwrap_or_default();
    let relation_preview = relation
        .as_ref()
        .map(|link| {
            format!(
                "{} · {}",
                link.product_name
                    .clone()
                    .unwrap_or_else(|| "使用商品主名称".into()),
                link.product_code
                    .clone()
                    .unwrap_or_else(|| "使用商品 SKU".into()),
            )
        })
        .unwrap_or_else(|| "未维护关系，将使用商品对外展示名称和 SKU".into());

    rsx! {
        form {
            class: "panel",
            onsubmit: move |event: Event<FormData>| {
                event.prevent_default();
                let quantity = match quantity().parse::<Decimal>() {
                    Ok(value) if value > Decimal::ZERO => value,
                    _ => { error.set(Some("数量必须大于 0".into())); return; }
                };
                let unit_price = match unit_price().parse::<Decimal>() {
                    Ok(value) if value >= Decimal::ZERO => value,
                    _ => { error.set(Some("单价必须大于或等于 0".into())); return; }
                };
                let (Ok(partner_id), Ok(warehouse_id), Ok(product_id)) = (
                    partner_id().parse::<Uuid>(), warehouse_id().parse::<Uuid>(), product_id().parse::<Uuid>(),
                ) else {
                    error.set(Some("请选择往来单位、仓库和商品".into()));
                    return;
                };
                let Ok(unit_id) = unit_id().parse::<Uuid>() else {
                    error.set(Some("请选择商品单位".into()));
                    return;
                };
                let line = OrderLineRequest { product_id, quantity, unit_price, unit_id: Some(unit_id) };
                busy.set(true);
                spawn(async move {
                    let result = if is_purchase {
                        ApiClient::new().create_purchase_order(CreatePurchaseOrderRequest {
                            supplier_id: partner_id, warehouse_id, lines: vec![line],
                        }).await.map(|order| order.id)
                    } else {
                        ApiClient::new().create_sales_order(CreateSalesOrderRequest {
                            customer_id: partner_id, warehouse_id, lines: vec![line],
                        }).await.map(|order| order.id)
                    };
                    match result {
                        Ok(id) => on_created.call(id),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            h3 { if is_purchase { "新建采购单" } else { "新建销售单" } }
            div { class: "form-grid",
                label { if is_purchase { "供应商" } else { "客户" }
                    select { value: "{partner_id}", onchange: move |e| partner_id.set(e.value()),
                        option { value: "", "请选择" }
                        for item in partner_options.clone() {
                            option { key: "{item.id}", value: "{item.id}", "{item.display_name}（{item.code}）" }
                        }
                    }
                }
                label { "仓库"
                    select { value: "{warehouse_id}", onchange: move |e| warehouse_id.set(e.value()),
                        option { value: "", "请选择" }
                        for item in warehouses.clone().into_iter().filter(|item| item.active) {
                            option { key: "{item.id}", value: "{item.id}", "{item.display_name}（{item.code}）" }
                        }
                    }
                }
                label { "商品"
                    select { value: "{product_id}", onchange: move |e| product_id.set(e.value()),
                        option { value: "", "请选择" }
                        for item in products.clone().into_iter().filter(|item| item.active) {
                            option { key: "{item.id}", value: "{item.id}", "{item.display_name}（{item.sku}）" }
                        }
                    }
                }
                label { "单位"
                    select { value: "{unit_id}", onchange: move |event| unit_id.set(event.value()),
                        option { value: "", "请选择" }
                        for unit in units().into_iter().filter(|unit| unit.active) {
                            option { key: "{unit.id}", value: "{unit.id}", "{unit.name}（1 {unit.name} = {unit.factor_to_base} 基准单位）" }
                        }
                    }
                }
                label { "输入数量" input { value: "{quantity}", oninput: move |e| quantity.set(e.value()) } }
                label { "所选单位单价" input { value: "{unit_price}", oninput: move |e| unit_price.set(e.value()) } }
                label { "换算预览"
                    p { class: "conversion-preview",
                        if let Some(value) = base_quantity {
                            "{quantity()} {unit_label} × {factor_label} = {value} 基准单位"
                        } else { "选择单位并输入数量后显示" }
                    }
                }
                label { "往来单位专属信息"
                    p { class: "conversion-preview", "{relation_preview}" }
                }
            }
            if products.is_empty() || warehouses.is_empty() || partner_options.is_empty() {
                p { class: "muted", "请先维护商品、仓库和对应类型的往来单位。" }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions", button { class: "primary", disabled: busy(), "创建单据" } }
        }
    }
}

#[component]
fn PurchaseDetail(
    id: Uuid,
    user: CurrentUser,
    on_notice: EventHandler<String>,
    on_back: EventHandler<()>,
) -> Element {
    let mut order = use_signal(|| None::<PurchaseOrderDto>);
    let mut products = use_signal(Vec::<ProductDto>::new);
    let mut partners = use_signal(Vec::<PartnerDto>::new);
    let mut quantities = use_signal(HashMap::<Uuid, Decimal>::new);
    let mut close_reason = use_signal(String::new);
    let mut show_close_form = use_signal(|| false);
    let mut closing = use_signal(|| false);
    let mut revision = use_signal(|| 0_u64);
    let mut error = use_signal(|| None::<String>);

    use_effect(move || {
        let _ = revision();
        spawn(async move {
            match ApiClient::new().purchase_order(id).await {
                Ok(value) => {
                    let mut map = HashMap::new();
                    for line in &value.lines {
                        map.insert(line.id, line.remaining_quantity);
                    }
                    quantities.set(map);
                    if value.status != "submitted" && value.status != "partially_received" {
                        show_close_form.set(false);
                    }
                    order.set(Some(value));
                }
                Err(message) => error.set(Some(message)),
            }
            if let Ok(page) = ApiClient::new().products("").await {
                products.set(page.items);
            }
            if let Ok(page) = ApiClient::new().partners("").await {
                partners.set(page.items);
            }
        });
    });

    rsx! {
        button { class: "ghost", onclick: move |_| on_back.call(()), "← 返回列表" }
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        if let Some(value) = order() {
            article { class: "panel",
                div { class: "panel-header",
                    div { h3 { "{value.order_no}" } span { class: status_class(&value.status), {status_label(&value.status)} } }
                }
                div { class: "detail-grid",
                    div { class: "detail-item", small { "供应商" } "{value.supplier_display_name.clone().unwrap_or_else(|| partner_name(&partners(), value.supplier_id))}" }
                    div { class: "detail-item", small { "仓库" } "{value.warehouse_display_name.clone().unwrap_or_else(|| short_id(value.warehouse_id))}" }
                    div { class: "detail-item", small { "总金额" } "¥{value.total_amount}" }
                    div { class: "detail-item", small { "更新时间" } {value.updated_at.format("%Y-%m-%d %H:%M").to_string()} }
                    if value.status == "closed_short" {
                        div { class: "detail-item", small { "短交结案原因" } {value.close_reason.clone().unwrap_or_default()} }
                        div { class: "detail-item", small { "结案时间" } {value.closed_at.map(|at| at.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()} }
                    }
                }
                div { class: "table-wrap",
                    table {
                        thead { tr { th { "商品 / 供应商专属名称" } th { "单位快照" } th { "换算率" } th { "订单输入数量" } th { "订单基准数量" } th { "已入库输入 / 基准" } th { "未交输入 / 基准" } th { "本次入库（输入）" } } }
                        tbody {
                            for line in value.lines.clone() {
                                tr { key: "{line.id}",
                                    td {
                                        strong { "{order_line_name(&products(), line.product_id, line.partner_product_name.as_deref(), line.product_display_name.as_deref())}" }
                                        small { class: "muted", "编码：{order_line_code(&products(), line.product_id, line.partner_product_code.as_deref())}" }
                                    }
                                    td { "{line.unit_name_snapshot}" }
                                    td { "{line.unit_factor}" }
                                    td { "{line.quantity}" }
                                    td { "{line.base_quantity}" }
                                    td { "{line.received_quantity} / {line.received_base_quantity}" }
                                    td {
                                        span { class: if line.remaining_quantity > Decimal::ZERO { "tag amber" } else { "tag green" },
                                            "{line.remaining_quantity} / {line.remaining_base_quantity}"
                                        }
                                    }
                                    td {
                                        input {
                                            disabled: value.status == "closed_short",
                                            r#type: "number",
                                            step: "any",
                                            value: "{quantities().get(&line.id).copied().unwrap_or_default()}",
                                            oninput: {
                                                let line_id = line.id;
                                                move |event| {
                                                    if let Ok(value) = event.value().parse::<Decimal>() {
                                                        quantities.write().insert(line_id, value);
                                                    }
                                                }
                                            },
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "actions",
                    if value.status == "draft" && user.can_manage_purchase() {
                        button { class: "primary", onclick: move |_| purchase_action(id, "submit", None, revision, on_notice), "提交" }
                    }
                    if matches!(value.status.as_str(), "draft" | "submitted") && user.can_manage_purchase() {
                        button { class: "danger", onclick: move |_| purchase_action(id, "cancel", None, revision, on_notice), "取消" }
                    }
                    if matches!(value.status.as_str(), "submitted" | "partially_received") && (user.can_manage_inventory() || user.can_manage_purchase()) {
                        button {
                            class: "secondary",
                            onclick: move |_| {
                                let lines: Vec<_> = quantities()
                                    .iter()
                                    .filter(|(_, quantity)| **quantity > Decimal::ZERO)
                                    .map(|(line_id, quantity)| ReceiptLineRequest {
                                        line_id: *line_id,
                                        quantity: *quantity,
                                    })
                                    .collect();
                                if lines.is_empty() { on_notice.call("请输入本次入库数量".into()); return; }
                                purchase_action(id, "receive", Some(json!({ "lines": lines })), revision, on_notice);
                            },
                            "确认入库"
                        }
                        if value.lines.iter().any(|line| line.remaining_quantity > Decimal::ZERO) {
                            button {
                                class: "danger",
                                disabled: closing(),
                                onclick: move |_| show_close_form.set(true),
                                "短交结案"
                            }
                        }
                    }
                }
                if show_close_form() {
                    form {
                        class: "panel close-short-form",
                        onsubmit: move |event| {
                            event.prevent_default();
                            let reason = close_reason().trim().to_string();
                            if reason.is_empty() {
                                on_notice.call("短交结案必须填写原因".into());
                                return;
                            }
                            closing.set(true);
                            spawn(async move {
                                let request = ClosePurchaseShortRequest { reason };
                                match ApiClient::new().purchase_action(id, "close-short", Some(serde_json::to_value(request).unwrap_or_default())).await {
                                    Ok(_) => {
                                        show_close_form.set(false);
                                        close_reason.set(String::new());
                                        revision.set(revision() + 1);
                                        on_notice.call("采购单已按短交结案，未交数量已保留并写入审计".into());
                                    }
                                    Err(message) => on_notice.call(message),
                                }
                                closing.set(false);
                            });
                        },
                        h4 { "确认短交结案" }
                        p { class: "muted", "结案后禁止继续到货；订单数量、已收数量与未交差异都会保留，不生成库存或成本调整。" }
                        label { "差异原因"
                            textarea {
                                value: "{close_reason()}",
                                placeholder: "例如：供应商确认剩余数量不再补发",
                                oninput: move |event| close_reason.set(event.value()),
                            }
                        }
                        div { class: "form-actions",
                            button { class: "primary", disabled: closing(), "确认结案" }
                            button { r#type: "button", class: "ghost", onclick: move |_| show_close_form.set(false), "取消" }
                        }
                    }
                }
            }
        } else if error().is_none() { div { class: "panel loading", "正在加载…" } }
    }
}

fn purchase_action(
    id: Uuid,
    action: &'static str,
    body: Option<serde_json::Value>,
    mut revision: Signal<u64>,
    on_notice: EventHandler<String>,
) {
    spawn(async move {
        match ApiClient::new().purchase_action(id, action, body).await {
            Ok(_) => {
                revision.set(revision() + 1);
                on_notice.call("采购单操作成功".into());
            }
            Err(message) => on_notice.call(message),
        }
    });
}

#[component]
fn SalesDetail(
    id: Uuid,
    user: CurrentUser,
    on_notice: EventHandler<String>,
    on_back: EventHandler<()>,
) -> Element {
    let mut order = use_signal(|| None::<SalesOrderDto>);
    let mut products = use_signal(Vec::<ProductDto>::new);
    let mut partners = use_signal(Vec::<PartnerDto>::new);
    let mut quantities = use_signal(HashMap::<Uuid, Decimal>::new);
    let revision = use_signal(|| 0_u64);
    let mut error = use_signal(|| None::<String>);

    use_effect(move || {
        let _ = revision();
        spawn(async move {
            match ApiClient::new().sales_order(id).await {
                Ok(value) => {
                    let mut map = HashMap::new();
                    for line in &value.lines {
                        map.insert(line.id, line.quantity - line.shipped_quantity);
                    }
                    quantities.set(map);
                    order.set(Some(value));
                }
                Err(message) => error.set(Some(message)),
            }
            if let Ok(page) = ApiClient::new().products("").await {
                products.set(page.items);
            }
            if let Ok(page) = ApiClient::new().partners("").await {
                partners.set(page.items);
            }
        });
    });

    rsx! {
        button { class: "ghost", onclick: move |_| on_back.call(()), "← 返回列表" }
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        if let Some(value) = order() {
            article { class: "panel",
                div { class: "panel-header",
                    div { h3 { "{value.order_no}" } span { class: status_class(&value.status), {status_label(&value.status)} } }
                }
                div { class: "detail-grid",
                    div { class: "detail-item", small { "客户" } "{value.customer_display_name.clone().unwrap_or_else(|| partner_name(&partners(), value.customer_id))}" }
                    div { class: "detail-item", small { "仓库" } "{value.warehouse_display_name.clone().unwrap_or_else(|| short_id(value.warehouse_id))}" }
                    div { class: "detail-item", small { "总金额" } "¥{value.total_amount}" }
                    div { class: "detail-item", small { "更新时间" } {value.updated_at.format("%Y-%m-%d %H:%M").to_string()} }
                }
                div { class: "table-wrap",
                    table {
                        thead { tr { th { "商品 / 客户专属名称" } th { "单位快照" } th { "换算率" } th { "订单输入数量" } th { "订单基准数量" } th { "已出库输入 / 基准" } th { "本次出库（输入）" } } }
                        tbody {
                            for line in value.lines.clone() {
                                tr { key: "{line.id}",
                                    td {
                                        strong { "{order_line_name(&products(), line.product_id, line.partner_product_name.as_deref(), line.product_display_name.as_deref())}" }
                                        small { class: "muted", "编码：{order_line_code(&products(), line.product_id, line.partner_product_code.as_deref())}" }
                                    }
                                    td { "{line.unit_name_snapshot}" }
                                    td { "{line.unit_factor}" }
                                    td { "{line.quantity}" }
                                    td { "{line.base_quantity}" }
                                    td { "{line.shipped_quantity} / {line.shipped_base_quantity}" }
                                    td {
                                        input {
                                            r#type: "number",
                                            step: "any",
                                            value: "{quantities().get(&line.id).copied().unwrap_or_default()}",
                                            oninput: {
                                                let line_id = line.id;
                                                move |event| {
                                                    if let Ok(value) = event.value().parse::<Decimal>() {
                                                        quantities.write().insert(line_id, value);
                                                    }
                                                }
                                            },
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "actions",
                    if value.status == "draft" && user.can_manage_sales() {
                        button { class: "primary", onclick: move |_| sales_action(id, "submit", None, revision, on_notice), "提交" }
                    }
                    if matches!(value.status.as_str(), "draft" | "submitted" | "partially_shipped") && user.can_manage_sales() {
                        button { class: "danger", onclick: move |_| sales_action(id, "cancel", None, revision, on_notice), "取消" }
                    }
                    if matches!(value.status.as_str(), "submitted" | "partially_shipped") && (user.can_manage_inventory() || user.can_manage_sales()) {
                        button {
                            class: "secondary",
                            onclick: move |_| {
                                let lines: Vec<_> = quantities()
                                    .iter()
                                    .filter(|(_, quantity)| **quantity > Decimal::ZERO)
                                    .map(|(line_id, quantity)| ShipmentLineRequest {
                                        line_id: *line_id,
                                        quantity: *quantity,
                                    })
                                    .collect();
                                if lines.is_empty() { on_notice.call("请输入本次出库数量".into()); return; }
                                sales_action(id, "ship", Some(json!({ "lines": lines })), revision, on_notice);
                            },
                            "确认出库"
                        }
                    }
                }
            }
        } else if error().is_none() { div { class: "panel loading", "正在加载…" } }
    }
}

fn sales_action(
    id: Uuid,
    action: &'static str,
    body: Option<serde_json::Value>,
    mut revision: Signal<u64>,
    on_notice: EventHandler<String>,
) {
    spawn(async move {
        match ApiClient::new().sales_action(id, action, body).await {
            Ok(_) => {
                revision.set(revision() + 1);
                on_notice.call("销售单操作成功".into());
            }
            Err(message) => on_notice.call(message),
        }
    });
}

fn partner_name(partners: &[PartnerDto], id: Uuid) -> String {
    partners
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.display_name.clone())
        .unwrap_or_else(|| short_id(id))
}

fn order_line_name(
    products: &[ProductDto],
    id: Uuid,
    snapshot: Option<&str>,
    display_name: Option<&str>,
) -> String {
    snapshot
        .map(str::to_string)
        .or_else(|| display_name.map(str::to_string))
        .or_else(|| {
            products
                .iter()
                .find(|item| item.id == id)
                .map(|item| item.display_name.clone())
        })
        .unwrap_or_else(|| short_id(id))
}

fn order_line_code(products: &[ProductDto], id: Uuid, snapshot: Option<&str>) -> String {
    snapshot
        .map(str::to_string)
        .or_else(|| {
            products
                .iter()
                .find(|item| item.id == id)
                .map(|item| item.sku.clone())
        })
        .unwrap_or_default()
}

pub fn status_label(status: &str) -> String {
    match status {
        "draft" => "草稿".into(),
        "submitted" => "已提交".into(),
        "partially_received" => "部分入库".into(),
        "closed_short" => "短交结案".into(),
        "partially_shipped" => "部分出库".into(),
        "received" | "shipped" | "completed" => "已完成".into(),
        "cancelled" => "已取消".into(),
        _ => status.to_string(),
    }
}

pub fn status_class(status: &str) -> &'static str {
    match status {
        "draft" => "tag",
        "submitted" | "partially_received" | "partially_shipped" => "tag amber",
        "received" | "completed" | "shipped" => "tag green",
        "closed_short" => "tag amber",
        "cancelled" => "tag red",
        _ => "tag blue",
    }
}
