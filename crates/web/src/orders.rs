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
                                        td { "{short_id(order.supplier_id)}" }
                                        td { "{short_id(order.warehouse_id)}" }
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
                                        td { "{short_id(order.customer_id)}" }
                                        td { "{short_id(order.warehouse_id)}" }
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
    let is_purchase = kind == OrderKind::Purchase;
    let partner_options: Vec<_> = partners
        .into_iter()
        .filter(|item| {
            if is_purchase {
                item.kind == "supplier"
            } else {
                item.kind == "customer"
            }
        })
        .collect();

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
                let line = OrderLineRequest { product_id, quantity, unit_price };
                busy.set(true);
                spawn(async move {
                    let result = if is_purchase {
                        ApiClient::new().create_purchase_order(CreatePurchaseOrderRequest {
                            supplier_id: partner_id, warehouse_id, lines: vec![line], metadata: serde_json::json!({}),
                        }).await.map(|order| order.id)
                    } else {
                        ApiClient::new().create_sales_order(CreateSalesOrderRequest {
                            customer_id: partner_id, warehouse_id, lines: vec![line], metadata: serde_json::json!({}),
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
                            option { key: "{item.id}", value: "{item.id}", "{item.name}（{item.code}）" }
                        }
                    }
                }
                label { "仓库"
                    select { value: "{warehouse_id}", onchange: move |e| warehouse_id.set(e.value()),
                        option { value: "", "请选择" }
                        for item in warehouses.clone() {
                            option { key: "{item.id}", value: "{item.id}", "{item.name}（{item.code}）" }
                        }
                    }
                }
                label { "商品"
                    select { value: "{product_id}", onchange: move |e| product_id.set(e.value()),
                        option { value: "", "请选择" }
                        for item in products.clone() {
                            option { key: "{item.id}", value: "{item.id}", "{item.name}（{item.sku}）" }
                        }
                    }
                }
                label { "数量" input { value: "{quantity}", oninput: move |e| quantity.set(e.value()) } }
                label { "单价" input { value: "{unit_price}", oninput: move |e| unit_price.set(e.value()) } }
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
    let mut quantities = use_signal(HashMap::<Uuid, Decimal>::new);
    let revision = use_signal(|| 0_u64);
    let mut error = use_signal(|| None::<String>);

    use_effect(move || {
        let _ = revision();
        spawn(async move {
            match ApiClient::new().purchase_order(id).await {
                Ok(value) => {
                    let mut map = HashMap::new();
                    for line in &value.lines {
                        map.insert(line.id, line.quantity - line.received_quantity);
                    }
                    quantities.set(map);
                    order.set(Some(value));
                }
                Err(message) => error.set(Some(message)),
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
                    div { class: "detail-item", small { "供应商" } "{short_id(value.supplier_id)}" }
                    div { class: "detail-item", small { "仓库" } "{short_id(value.warehouse_id)}" }
                    div { class: "detail-item", small { "总金额" } "¥{value.total_amount}" }
                    div { class: "detail-item", small { "更新时间" } {value.updated_at.format("%Y-%m-%d %H:%M").to_string()} }
                }
                div { class: "table-wrap",
                    table {
                        thead { tr { th { "商品" } th { "订单数量" } th { "已入库" } th { "待入库" } th { "本次入库" } } }
                        tbody {
                            for line in value.lines.clone() {
                                tr { key: "{line.id}",
                                    td { "{short_id(line.product_id)}" }
                                    td { "{line.quantity}" }
                                    td { "{line.received_quantity}" }
                                    td { "{line.quantity - line.received_quantity}" }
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
                    if value.status == "draft" && user.can_manage_purchase() {
                        button { class: "primary", onclick: move |_| purchase_action(id, "submit", None, revision, on_notice), "提交" }
                    }
                    if matches!(value.status.as_str(), "draft" | "submitted" | "partially_received") && user.can_manage_purchase() {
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
                    div { class: "detail-item", small { "客户" } "{short_id(value.customer_id)}" }
                    div { class: "detail-item", small { "仓库" } "{short_id(value.warehouse_id)}" }
                    div { class: "detail-item", small { "总金额" } "¥{value.total_amount}" }
                    div { class: "detail-item", small { "更新时间" } {value.updated_at.format("%Y-%m-%d %H:%M").to_string()} }
                }
                div { class: "table-wrap",
                    table {
                        thead { tr { th { "商品" } th { "订单数量" } th { "已出库" } th { "待出库" } th { "本次出库" } } }
                        tbody {
                            for line in value.lines.clone() {
                                tr { key: "{line.id}",
                                    td { "{short_id(line.product_id)}" }
                                    td { "{line.quantity}" }
                                    td { "{line.shipped_quantity}" }
                                    td { "{line.quantity - line.shipped_quantity}" }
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

pub fn status_label(status: &str) -> String {
    match status {
        "draft" => "草稿".into(),
        "submitted" => "已提交".into(),
        "partially_received" => "部分入库".into(),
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
        "cancelled" => "tag red",
        _ => "tag blue",
    }
}
