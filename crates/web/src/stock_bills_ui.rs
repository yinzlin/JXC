use std::collections::HashMap;

use dioxus::prelude::*;
use jxc_contracts::*;
use rust_decimal::Decimal;
use serde_json::json;
use uuid::Uuid;

use crate::{
    api::{ApiClient, stock_bills_export_url},
    app::short_id,
    layout::Pagination,
};

const BILL_TYPES: [(&str, &str); 12] = [
    ("purchase_in", "采购入库"),
    ("sale_out", "销售出库"),
    ("material_out", "领料出库"),
    ("produce_in", "生产入库"),
    ("return_in", "销售退货入库"),
    ("return_out", "采购退货出库"),
    ("transfer", "库存调拨"),
    ("check", "库存盘点"),
    ("damage", "报损报溢"),
    ("other_in", "其他入库"),
    ("other_out", "其他出库"),
    ("cost_adjust", "成本调整"),
];

const STATUSES: [(&str, &str); 6] = [
    ("draft", "草稿"),
    ("submitted", "已提交"),
    ("approved", "已审核"),
    ("executing", "执行中"),
    ("closed", "已关闭"),
    ("void", "已作废"),
];

fn bill_type_label(value: &str) -> &'static str {
    BILL_TYPES
        .iter()
        .find(|(code, _)| *code == value)
        .map(|(_, label)| *label)
        .unwrap_or("未知类型")
}

fn bill_status_label(value: &str) -> String {
    STATUSES
        .iter()
        .find(|(code, _)| *code == value)
        .map(|(_, label)| (*label).to_string())
        .unwrap_or_else(|| value.to_string())
}

fn bill_status_class(status: &str) -> &'static str {
    match status {
        "draft" => "tag",
        "submitted" | "approved" | "executing" => "tag amber",
        "closed" => "tag green",
        "void" => "tag red",
        _ => "tag blue",
    }
}

/// 与后端 `StockBillService::require_bill_role` 保持一致的录入权限判断。
fn can_operate(user: &CurrentUser, bill_type: &str) -> bool {
    match bill_type {
        "purchase_in" => user.can_manage_inventory() || user.can_manage_purchase(),
        "sale_out" | "return_in" => user.can_manage_inventory() || user.can_manage_sales(),
        _ => user.can_manage_inventory(),
    }
}

fn is_return(bill_type: &str) -> bool {
    matches!(bill_type, "return_in" | "return_out")
}

#[derive(Clone, PartialEq)]
struct LineDraft {
    sku_id: String,
    batch_no: String,
    expire_date: String,
    quantity: String,
    unit_price: String,
    direction: String,
    source_detail_id: String,
}

impl LineDraft {
    fn new() -> Self {
        Self {
            sku_id: String::new(),
            batch_no: String::new(),
            expire_date: String::new(),
            quantity: "1".into(),
            unit_price: String::new(),
            direction: String::new(),
            source_detail_id: String::new(),
        }
    }
}

#[component]
pub fn StockBillsPage(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let mut revision = use_signal(|| 0_u64);
    let mut items = use_signal(Vec::<StockBillListItemDto>::new);
    let mut warehouses = use_signal(Vec::<WarehouseDto>::new);
    let mut skus = use_signal(Vec::<SkuDto>::new);
    let mut partners = use_signal(Vec::<PartnerDto>::new);
    let mut employees = use_signal(Vec::<EmployeeDto>::new);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut selected = use_signal(|| None::<Uuid>);
    let mut offset = use_signal(|| 0_i64);
    let mut total = use_signal(|| 0_i64);
    let mut filter_type = use_signal(String::new);
    let mut filter_status = use_signal(String::new);
    let mut filter_warehouse = use_signal(String::new);

    let active_filters: Vec<(&str, String)> = [
        ("bill_type", filter_type()),
        ("status", filter_status()),
        ("warehouse_id", filter_warehouse()),
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .collect();

    use_effect(move || {
        let _ = revision();
        let _ = filter_type();
        let _ = filter_status();
        let _ = filter_warehouse();
        let offset = offset();
        let filters: Vec<(&str, String)> = [
            ("bill_type", filter_type()),
            ("status", filter_status()),
            ("warehouse_id", filter_warehouse()),
        ]
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .collect();
        loading.set(true);
        error.set(None);
        spawn(async move {
            let api = ApiClient::new();
            match api.stock_bills_page(&filters, 20, offset).await {
                Ok(page) => {
                    total.set(page.total);
                    items.set(page.items);
                }
                Err(message) => {
                    error.set(Some(message));
                    loading.set(false);
                    return;
                }
            }
            if let Ok(page) = api.warehouses("").await {
                warehouses.set(page.items);
            }
            if let Ok(list) = api.skus().await {
                skus.set(list);
            }
            if let Ok(page) = api.partners("").await {
                partners.set(page.items);
            }
            if let Ok(list) = api.employees().await {
                employees.set(list);
            }
            loading.set(false);
        });
    });

    if let Some(id) = selected() {
        return rsx! {
            StockBillDetail {
                key: "bill-detail-{id}",
                id,
                user: user.clone(),
                on_notice,
                on_back: move |_| {
                    selected.set(None);
                    revision.set(revision() + 1);
                },
            }
        };
    }

    let can_create =
        user.can_manage_inventory() || user.can_manage_purchase() || user.can_manage_sales();
    let export_url = stock_bills_export_url(&active_filters);

    rsx! {
        div { class: "panel-header",
            div {
                h3 { "库存单据" }
                span { class: "muted", "统一单据覆盖入库、出库、调拨、盘点与报损" }
            }
            div { class: "actions",
                button {
                    class: "secondary",
                    onclick: move |_| {
                        #[cfg(target_arch = "wasm32")]
                        {
                            let url = export_url.clone();
                            let _ = web_sys::window()
                                .and_then(|window| window.open_with_url_and_target(&url, "_blank").ok());
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        let _ = &export_url;
                    },
                    "导出 CSV"
                }
                if can_create {
                    button { class: "primary", onclick: move |_| show_form.set(true), "新建单据" }
                }
            }
        }
        if show_form() {
            StockBillForm {
                user: user.clone(),
                warehouses: warehouses(),
                skus: skus(),
                partners: partners(),
                employees: employees(),
                on_created: move |id| {
                    show_form.set(false);
                    selected.set(Some(id));
                    on_notice.call("单据已创建".into());
                },
                on_cancel: move |_| show_form.set(false),
            }
        }
        div { class: "panel filter-bar",
            label { "类型"
                select {
                    value: "{filter_type}",
                    onchange: move |event| { filter_type.set(event.value()); offset.set(0); },
                    option { value: "", "全部" }
                    for (code, label) in BILL_TYPES {
                        option { key: "{code}", value: "{code}", "{label}" }
                    }
                }
            }
            label { "状态"
                select {
                    value: "{filter_status}",
                    onchange: move |event| { filter_status.set(event.value()); offset.set(0); },
                    option { value: "", "全部" }
                    for (code, label) in STATUSES {
                        option { key: "{code}", value: "{code}", "{label}" }
                    }
                }
            }
            label { "仓库"
                select {
                    value: "{filter_warehouse}",
                    onchange: move |event| { filter_warehouse.set(event.value()); offset.set(0); },
                    option { value: "", "全部授权仓库" }
                    for warehouse in warehouses().into_iter().filter(|item| item.active) {
                        option { key: "{warehouse.id}", value: "{warehouse.id}", "{warehouse.display_name}（{warehouse.code}）" }
                    }
                }
            }
        }
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        if loading() {
            div { class: "panel loading", "正在加载…" }
        } else {
            div {
                div { class: "table-wrap",
                    table {
                        thead { tr {
                            th { "单号" } th { "类型" } th { "状态" } th { "仓库" }
                            th { "来源单号" } th { "明细" } th { "金额" } th { "成本" }
                            th { "更新时间" } th { "操作" }
                        } }
                        tbody {
                            for item in items() {
                                tr { key: "{item.id}",
                                    td { strong { "{item.bill_no}" } }
                                    td { {bill_type_label(&item.bill_type).to_string()} }
                                    td { span { class: bill_status_class(&item.status), {bill_status_label(&item.status).to_string()} } }
                                    td { {warehouse_name(&warehouses(), item.warehouse_id)} }
                                    td {
                                        if let Some(source) = item.source_doc_no.clone() {
                                            "{source}"
                                        } else if item.legacy_order_id.is_some() {
                                            span { class: "muted", "旧订单 {short_id(item.legacy_order_id.unwrap_or_default())}" }
                                        } else { "—" }
                                    }
                                    td { "{item.detail_count}" }
                                    td { "¥{item.total_amount}" }
                                    td { "¥{item.total_cost_amount}" }
                                    td { {item.updated_at.format("%Y-%m-%d %H:%M").to_string()} }
                                    td { button { class: "secondary", onclick: move |_| selected.set(Some(item.id)), "详情" } }
                                }
                            }
                        }
                    }
                    if items().is_empty() { div { class: "empty", "暂无库存单据。" } }
                }
                Pagination { total: total(), offset: offset(), limit: 20, on_change: move |value| offset.set(value) }
            }
        }
    }
}

#[component]
fn StockBillForm(
    user: CurrentUser,
    warehouses: Vec<WarehouseDto>,
    skus: Vec<SkuDto>,
    partners: Vec<PartnerDto>,
    employees: Vec<EmployeeDto>,
    on_created: EventHandler<Uuid>,
    on_cancel: EventHandler<()>,
) -> Element {
    let mut bill_type = use_signal(|| "purchase_in".to_string());
    let mut warehouse_id = use_signal(String::new);
    let mut target_warehouse_id = use_signal(String::new);
    let mut transit_warehouse_id = use_signal(String::new);
    let mut partner_id = use_signal(String::new);
    let mut reason = use_signal(String::new);
    let mut responsible = use_signal(String::new);
    let mut remark = use_signal(String::new);
    let mut source_bill_id = use_signal(String::new);
    let mut source_bill = use_signal(|| None::<StockBillDto>);
    let mut lines = use_signal(|| vec![LineDraft::new()]);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);

    let kind = bill_type();
    let needs_target = kind == "transfer";
    let is_check = kind == "check";
    let is_damage = kind == "damage";
    let is_cost_adjust = kind == "cost_adjust";
    let returns = is_return(&kind);
    let needs_price = matches!(
        kind.as_str(),
        "purchase_in" | "sale_out" | "return_in" | "return_out" | "check" | "cost_adjust"
    );
    let active_warehouses: Vec<_> = warehouses
        .iter()
        .filter(|item| item.active)
        .cloned()
        .collect();
    let active_skus: Vec<_> = skus.iter().filter(|item| item.active).cloned().collect();
    let partner_options: Vec<_> = partners
        .iter()
        .filter(|item| {
            item.active
                && match kind.as_str() {
                    "purchase_in" | "return_out" => {
                        item.roles.iter().any(|role| role == "supplier")
                    }
                    "sale_out" | "return_in" => item.roles.iter().any(|role| role == "customer"),
                    _ => true,
                }
        })
        .cloned()
        .collect();
    let source_details: Vec<_> = source_bill().map(|bill| bill.details).unwrap_or_default();
    let user_for_type = user.clone();

    rsx! {
        form {
            class: "panel",
            onsubmit: move |event: Event<FormData>| {
                event.prevent_default();
                if busy() { return; }
                let Ok(warehouse) = warehouse_id().parse::<Uuid>() else {
                    error.set(Some("请选择记账仓库".into())); return;
                };
                let target = if needs_target {
                    let Ok(value) = target_warehouse_id().parse::<Uuid>() else {
                        error.set(Some("调拨单必须选择目标仓库".into())); return;
                    };
                    if value == warehouse {
                        error.set(Some("源仓库和目标仓库不能相同".into())); return;
                    }
                    Some(value)
                } else { None };
                let transit = if needs_target && !transit_warehouse_id().is_empty() {
                    match transit_warehouse_id().parse::<Uuid>() {
                        Ok(value) if value != warehouse && Some(value) != target => Some(value),
                        _ => {
                            error.set(Some("在途仓不能与源仓或目标仓相同".into()));
                            return;
                        }
                    }
                } else { None };
                let source = if returns {
                    let Ok(value) = source_bill_id().parse::<Uuid>() else {
                        error.set(Some("退货单必须选择来源单据".into())); return;
                    };
                    Some(value)
                } else { None };
                if is_damage && reason().trim().is_empty() {
                    error.set(Some("报损报溢单必须填写原因".into())); return;
                }
                if is_damage {
                    let Ok(value) = responsible().parse::<Uuid>() else {
                        error.set(Some("报损报溢单必须选择责任人".into())); return;
                    };
                    let _ = value;
                }
                let mut request_lines = Vec::new();
                for (index, line) in lines().into_iter().enumerate() {
                    let Ok(sku) = line.sku_id.parse::<Uuid>() else {
                        error.set(Some(format!("第 {} 行请选择 SKU", index + 1))); return;
                    };
                    let quantity = if is_check {
                        "0".to_string()
                    } else {
                        match line.quantity.parse::<Decimal>() {
                            Ok(value) if value > Decimal::ZERO => value.to_string(),
                            _ => { error.set(Some(format!("第 {} 行数量必须为大于 0 的十进制数", index + 1))); return; }
                        }
                    };
                    let unit_price = if line.unit_price.trim().is_empty() {
                        None
                    } else {
                        match line.unit_price.parse::<Decimal>() {
                            Ok(value) if value >= Decimal::ZERO => Some(value.to_string()),
                            _ => { error.set(Some(format!("第 {} 行单价格式无效", index + 1))); return; }
                        }
                    };
                    let direction = if is_damage {
                        if !matches!(line.direction.as_str(), "in" | "out") {
                            error.set(Some(format!("第 {} 行必须选择报溢(in)或报损(out)方向", index + 1))); return;
                        }
                        Some(line.direction.clone())
                    } else { None };
                    let source_detail_id = if returns {
                        let Ok(value) = line.source_detail_id.parse::<Uuid>() else {
                            error.set(Some(format!("第 {} 行必须选择来源明细", index + 1))); return;
                        };
                        Some(value)
                    } else { None };
                    let expire_date = if line.expire_date.trim().is_empty() {
                        None
                    } else {
                        match chrono::NaiveDate::parse_from_str(line.expire_date.trim(), "%Y-%m-%d") {
                            Ok(value) => Some(value),
                            Err(_) => {
                                error.set(Some("效期格式必须为 YYYY-MM-DD".into()));
                                return;
                            }
                        }
                    };
                    request_lines.push(CreateStockBillLineRequest {
                        sku_id: sku,
                        batch_no: (!line.batch_no.trim().is_empty()).then(|| line.batch_no.trim().to_string()),
                        expire_date,
                        quantity,
                        unit_price,
                        direction,
                        source_detail_id,
                        remark: None,
                    });
                }
                if request_lines.is_empty() {
                    error.set(Some("至少需要一条明细".into())); return;
                }
                let request = CreateStockBillRequest {
                    bill_type: kind.clone(),
                    bill_date: None,
                    warehouse_id: Some(warehouse),
                    target_warehouse_id: target,
                    transit_warehouse_id: transit,
                    partner_id: partner_id().parse::<Uuid>().ok(),
                    source_bill_id: source,
                    source_doc_no: source_bill().map(|bill| bill.bill_no),
                    reason: (!reason().trim().is_empty()).then(|| reason().trim().to_string()),
                    responsible_employee_id: responsible().parse::<Uuid>().ok(),
                    remark: (!remark().trim().is_empty()).then(|| remark().trim().to_string()),
                    lines: request_lines,
                };
                busy.set(true);
                spawn(async move {
                    match ApiClient::new().create_stock_bill(request).await {
                        Ok(bill) => on_created.call(bill.id),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            h3 { "新建库存单据" }
            div { class: "form-grid",
                label { "单据类型"
                    select {
                        value: "{bill_type}",
                        onchange: move |event| {
                            let next = event.value();
                            if !can_operate(&user_for_type, &next) {
                                error.set(Some(format!(
                                    "当前角色无权录入{}单",
                                    bill_type_label(&next)
                                )));
                            } else {
                                error.set(None);
                            }
                            bill_type.set(next);
                            source_bill.set(None);
                        },
                        for (code, label) in BILL_TYPES {
                            option { key: "{code}", value: "{code}", disabled: !can_operate(&user, code), "{label}" }
                        }
                    }
                }
                label { "记账仓库"
                    select { value: "{warehouse_id}", onchange: move |event| warehouse_id.set(event.value()),
                        option { value: "", "请选择" }
                        for item in active_warehouses.clone() {
                            option { key: "{item.id}", value: "{item.id}", "{item.display_name}（{item.code}）" }
                        }
                    }
                }
                if needs_target {
                    label { "目标仓库"
                        select { value: "{target_warehouse_id}", onchange: move |event| target_warehouse_id.set(event.value()),
                            option { value: "", "请选择" }
                            for item in active_warehouses.clone() {
                                option { key: "{item.id}", value: "{item.id}", "{item.display_name}（{item.code}）" }
                            }
                        }
                    }
                }
                if needs_target {
                    label { "在途仓"
                        select { value: "{transit_warehouse_id}", onchange: move |event| transit_warehouse_id.set(event.value()),
                            option { value: "", "跟随系统默认（未配置则即时调拨）" }
                            for item in active_warehouses.clone() {
                                option { key: "{item.id}", value: "{item.id}", "{item.display_name}（{item.code}）" }
                            }
                        }
                    }
                }
                if returns {
                    label { "来源单据 ID"
                        div { class: "actions inline",
                            input {
                                placeholder: "粘贴来源单据详情页的 ID",
                                value: "{source_bill_id}",
                                oninput: move |event| source_bill_id.set(event.value()),
                            }
                            button {
                                r#type: "button",
                                class: "secondary",
                                onclick: move |_| {
                                    error.set(None);
                                    let Ok(id) = source_bill_id().parse::<Uuid>() else {
                                        error.set(Some("来源单据 ID 无效".into())); return;
                                    };
                                    let expected = if bill_type() == "return_in" { "sale_out" } else { "purchase_in" };
                                    spawn(async move {
                                        match ApiClient::new().stock_bill(id).await {
                                            Ok(bill) if bill.bill_type == expected => source_bill.set(Some(bill)),
                                            Ok(bill) => error.set(Some(format!(
                                                "来源单类型为{}，与当前退货类型不匹配",
                                                bill_type_label(&bill.bill_type)
                                            ))),
                                            Err(message) => error.set(Some(message)),
                                        }
                                    });
                                },
                                "加载"
                            }
                        }
                    }
                }
                if !returns && !is_check && !is_cost_adjust {
                    label { "往来单位（可选）"
                        select { value: "{partner_id}", onchange: move |event| partner_id.set(event.value()),
                            option { value: "", "不指定" }
                            for item in partner_options.clone() {
                                option { key: "{item.id}", value: "{item.id}", "{item.display_name}（{item.code}）" }
                            }
                        }
                    }
                }
                if is_damage {
                    label { "原因"
                        input { value: "{reason}", oninput: move |event| reason.set(event.value()), placeholder: "必填" }
                    }
                    label { "责任人"
                        select { value: "{responsible}", onchange: move |event| responsible.set(event.value()),
                            option { value: "", "请选择" }
                            for item in employees.iter().filter(|item| item.active) {
                                option { key: "{item.id}", value: "{item.id}", "{item.name}（{item.code}）" }
                            }
                        }
                    }
                }
                label { "备注"
                    input { value: "{remark}", oninput: move |event| remark.set(event.value()) }
                }
            }
            h4 { "单据明细" }
            if is_check {
                p { class: "muted", "盘点单创建时自动冻结账面数量，执行时录入实盘数。" }
            }
            if is_cost_adjust {
                p { class: "muted", "成本调整不改变库存数量；单价填写目标新均价，数量仅用于单据执行完成状态。" }
            }
            div { class: "table-wrap",
                table {
                    thead { tr {
                        th { "SKU" } th { "批次" } th { "效期" }
                        if !is_check { th { "数量" } }
                        if needs_price { th { if is_cost_adjust { "目标新均价" } else if is_check { "盘盈单价（可选）" } else { "单价" } } }
                        if is_damage { th { "方向" } }
                        if returns { th { "来源明细" } }
                        th { "" }
                    } }
                    tbody {
                        for (index, line) in lines().into_iter().enumerate() {
                            tr { key: "line-{index}",
                                td {
                                    select {
                                        value: "{line.sku_id}",
                                        onchange: move |event| lines.write()[index].sku_id = event.value(),
                                        option { value: "", "请选择" }
                                        for sku in active_skus.clone() {
                                            option { key: "{sku.id}", value: "{sku.id}", "{sku.sku_code}（{sku.unit_name}）" }
                                        }
                                    }
                                }
                                td { input {
                                    value: "{line.batch_no}",
                                    oninput: move |event| lines.write()[index].batch_no = event.value(),
                                } }
                                td { input {
                                    r#type: "date",
                                    title: "批次效期，可留空",
                                    value: "{line.expire_date}",
                                    oninput: move |event| lines.write()[index].expire_date = event.value(),
                                } }
                                if !is_check {
                                    td { input {
                                        value: "{line.quantity}",
                                        oninput: move |event| lines.write()[index].quantity = event.value(),
                                    } }
                                }
                                if needs_price {
                                    td { input {
                                        value: "{line.unit_price}",
                                        oninput: move |event| lines.write()[index].unit_price = event.value(),
                                    } }
                                }
                                if is_damage {
                                    td {
                                        select {
                                            value: "{line.direction}",
                                            onchange: move |event| lines.write()[index].direction = event.value(),
                                            option { value: "", "请选择" }
                                            option { value: "out", "报损（出库）" }
                                            option { value: "in", "报溢（入库）" }
                                        }
                                    }
                                }
                                if returns {
                                    td {
                                        select {
                                            value: "{line.source_detail_id}",
                                            onchange: move |event| lines.write()[index].source_detail_id = event.value(),
                                            option { value: "", "请选择" }
                                            for detail in source_details.clone() {
                                                option { key: "{detail.id}", value: "{detail.id}", "行{detail.line_no} · {detail.quantity}" }
                                            }
                                        }
                                    }
                                }
                                td {
                                    button {
                                        r#type: "button",
                                        class: "ghost",
                                        disabled: lines().len() <= 1,
                                        onclick: move |_| { lines.write().remove(index); },
                                        "×"
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "form-actions",
                button {
                    r#type: "button",
                    class: "secondary",
                    onclick: move |_| lines.write().push(LineDraft::new()),
                    "添加明细"
                }
                button { class: "primary", disabled: busy(), if busy() { "创建中…" } else { "创建单据" } }
                button { r#type: "button", class: "ghost", disabled: busy(), onclick: move |_| on_cancel.call(()), "取消" }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
        }
    }
}

#[component]
fn StockBillDetail(
    id: Uuid,
    user: CurrentUser,
    on_notice: EventHandler<String>,
    on_back: EventHandler<()>,
) -> Element {
    let mut bill = use_signal(|| None::<StockBillDto>);
    let mut warehouses = use_signal(Vec::<WarehouseDto>::new);
    let mut skus = use_signal(Vec::<SkuDto>::new);
    let mut employees = use_signal(Vec::<EmployeeDto>::new);
    let mut count_policy = use_signal(|| None::<CountPolicyDto>);
    let mut quantities = use_signal(HashMap::<Uuid, String>::new);
    let mut layer_options = use_signal(HashMap::<Uuid, Vec<CostLayerDto>>::new);
    let mut selected_layers = use_signal(HashMap::<Uuid, Option<Uuid>>::new);
    let mut revision = use_signal(|| 0_u64);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);

    use_effect(move || {
        let _ = revision();
        spawn(async move {
            let api = ApiClient::new();
            match api.stock_bill(id).await {
                Ok(value) => {
                    let mut map = HashMap::new();
                    let mut seen_skus = Vec::new();
                    for line in &value.details {
                        let planned = line.quantity.parse::<Decimal>().unwrap_or(Decimal::ZERO);
                        let executed = line
                            .executed_quantity
                            .parse::<Decimal>()
                            .unwrap_or(Decimal::ZERO);
                        let default = if value.bill_type == "check" {
                            line.counted_quantity
                                .clone()
                                .unwrap_or_else(|| planned.to_string())
                        } else {
                            (planned - executed).max(Decimal::ZERO).to_string()
                        };
                        map.insert(line.id, default);
                        if !seen_skus.contains(&line.sku_id) {
                            seen_skus.push(line.sku_id);
                        }
                    }
                    let layer_warehouse = value
                        .transit_warehouse_id
                        .filter(|_| value.is_in_transit())
                        .or(value.warehouse_id);
                    let mut options = HashMap::new();
                    if let Some(warehouse_id) = layer_warehouse {
                        for sku_id in seen_skus {
                            if let Ok(layers) = api.cost_layers(warehouse_id, sku_id).await {
                                options.insert(sku_id, layers);
                            }
                        }
                    }
                    layer_options.set(options);
                    selected_layers.set(HashMap::new());
                    quantities.set(map);
                    bill.set(Some(value));
                }
                Err(message) => error.set(Some(message)),
            }
            if let Ok(page) = api.warehouses("").await {
                warehouses.set(page.items);
            }
            if let Ok(list) = api.skus().await {
                skus.set(list);
            }
            if let Ok(list) = api.employees().await {
                employees.set(list);
            }
            if let Ok(policy) = api.count_policy().await {
                count_policy.set(Some(policy));
            }
        });
    });

    let run_action = {
        let busy = busy;
        let revision = revision;
        move |action: &'static str, body: Option<serde_json::Value>| {
            bill_action(id, action, body, busy, revision, on_notice);
        }
    };
    let mut release_reason = use_signal(String::new);
    let mut release_expired = use_signal(|| false);
    let run_receive = move |shortage: bool| {
        if busy() {
            return;
        }
        let reason = release_reason().trim().to_string();
        if release_expired() && reason.is_empty() {
            on_notice.call("过期批次放行必须填写原因".into());
            return;
        }
        let lines: Vec<ExecuteStockBillLineRequest> = quantities()
            .iter()
            .filter_map(|(detail_id, quantity)| {
                let quantity = quantity.trim();
                if quantity.is_empty() || quantity.parse::<Decimal>().is_err() {
                    return None;
                }
                Some(ExecuteStockBillLineRequest {
                    detail_id: *detail_id,
                    quantity: quantity.to_string(),
                    cost_layer_id: selected_layers().get(detail_id).copied().flatten(),
                })
            })
            .collect();
        if lines.is_empty() {
            on_notice.call("请输入本次到货数量".into());
            return;
        }
        let request = ReceiveTransitRequest {
            lines,
            shortage,
            release_expired: release_expired(),
            release_reason: (!reason.is_empty()).then_some(reason),
        };
        let mut busy = busy;
        let mut revision = revision;
        busy.set(true);
        spawn(async move {
            match ApiClient::new().receive_transit(id, request).await {
                Ok(_) => {
                    revision.set(revision() + 1);
                    on_notice.call(if shortage {
                        "到货已确认，差额已作为在途损耗核销".into()
                    } else {
                        "到货已确认".into()
                    });
                }
                Err(message) => on_notice.call(message),
            }
            busy.set(false);
        });
    };

    rsx! {
        button { class: "ghost", onclick: move |_| on_back.call(()), "← 返回列表" }
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        if let Some(value) = bill() {
            article { class: "panel",
                div { class: "panel-header",
                    div {
                        h3 { "{value.bill_no}" }
                        span { class: bill_status_class(&value.status), {bill_status_label(&value.status).to_string()} }
                        span { class: "muted", " · {bill_type_label(&value.bill_type)} · 版本 v{value.version}" }
                    }
                }
                div { class: "detail-grid",
                    if value.bill_type == "check" {
                        if let Some(policy) = count_policy() {
                            div { class: "detail-item", small { "冻结策略" }
                                if policy.freeze_mode == "snapshot" { "快照模式：可重算后继续盘点" } else { "严格冻结" }
                            }
                            div { class: "detail-item", small { "盘盈成本" }
                                {match policy.gain_cost_method.as_str() {
                                    "specified" => "按明细指定单价",
                                    "last_receipt" => "最近非盘点入库成本",
                                    _ => "当前移动平均成本",
                                }}
                            }
                        }
                    }
                    div { class: "detail-item", small { "记账仓库" } {warehouse_name(&warehouses(), value.warehouse_id)} }
                    if let Some(target) = value.target_warehouse_id {
                        div { class: "detail-item", small { "目标仓库" } {warehouse_name(&warehouses(), Some(target))} }
                    }
                    if let Some(source) = value.source_doc_no.clone() {
                        div { class: "detail-item", small { "来源单号" } "{source}" }
                    }
                    if let Some(legacy) = value.legacy_order_id {
                        div { class: "detail-item", small { "旧订单 ID" } {short_id(legacy).to_string()} }
                    }
                    if let Some(reason) = value.reason.clone() {
                        div { class: "detail-item", small { "原因" } "{reason}" }
                    }
                    if let Some(responsible) = value.responsible_employee_id {
                        div { class: "detail-item", small { "责任人" } {employee_name(&employees(), responsible).to_string()} }
                    }
                    div { class: "detail-item", small { "单据 ID" } {short_id(value.id).to_string()} }
                    div { class: "detail-item", small { "更新时间" } {value.updated_at.format("%Y-%m-%d %H:%M").to_string()} }
                }
                div { class: "table-wrap",
                    table {
                        thead { tr {
                            th { "行" } th { "SKU" } th { "批次" } th { "效期" } th { "数量" } th { "已执行" }
                            if value.bill_type == "check" { th { "实盘" } th { "差异（实盘−账面）" } }
                            if value.bill_type == "damage" { th { "方向" } }
                            th { "单价" } th { "金额" } th { "成本单价" } th { "成本金额" }
                        } }
                        tbody {
                            for line in value.details.clone() {
                                tr { key: "{line.id}",
                                    td { "{line.line_no}" }
                                    td { strong { {sku_label(&skus(), line.sku_id).to_string()} } }
                                    td { if line.batch_no.is_empty() { "—" } else { "{line.batch_no}" } }
                                    td { {line.expire_date.map(|date| date.format("%Y-%m-%d").to_string()).unwrap_or_else(|| "—".into())} }
                                    td { "{line.quantity}" }
                                    td { "{line.executed_quantity}" }
                                    if value.bill_type == "check" {
                                        td { {line.counted_quantity.clone().unwrap_or_else(|| "—".to_string())} }
                                        td {
                                            if let Some(counted) = line.counted_quantity.as_deref() {
                                                span { class: format!("tag {}", count_difference(counted, &line.quantity).1), "{count_difference(counted, &line.quantity).0}" }
                                            } else {
                                                span { class: "muted", "未录入" }
                                            }
                                        }
                                    }
                                    if value.bill_type == "damage" {
                                        td { match line.direction.as_deref() {
                                            Some("in") => "报溢",
                                            Some("out") => "报损",
                                            _ => "—",
                                        } }
                                    }
                                    td { {line.unit_price.clone().unwrap_or_else(|| "—".to_string())} }
                                    td { {line.amount.clone().unwrap_or_else(|| "—".to_string())} }
                                    td { {line.cost_price.clone().unwrap_or_else(|| "—".to_string())} }
                                    td { {line.cost_amount.clone().unwrap_or_else(|| "—".to_string())} }
                                }
                            }
                        }
                    }
                }
                if matches!(value.status.as_str(), "approved" | "executing") && can_operate(&user, &value.bill_type) {
                    div { class: "table-wrap",
                        h4 { if value.bill_type == "check" { "录入实盘数量" } else { "本次执行数量" } }
                        table {
                            thead { tr { th { "行" } th { "SKU" } th { "剩余 / 账面" } th { if value.bill_type == "check" { "实盘数量" } else { "本次数量" } } if value.bill_type != "check" { th { "成本层" } } if value.bill_type == "check" { th { "即时差异" } } } }
                            tbody {
                                for line in value.details.clone() {
                                    tr { key: "exec-{line.id}",
                                        td { "{line.line_no}" }
                                        td { {sku_label(&skus(), line.sku_id).to_string()} }
                                        td {
                                            if value.bill_type == "check" {
                                                "{line.quantity}"
                                            } else {
                                                {remaining_label(&line).to_string()}
                                            }
                                        }
                                        td {
                                            input {
                                                value: "{quantities().get(&line.id).cloned().unwrap_or_default()}",
                                                oninput: {
                                                    let line_id = line.id;
                                                    move |event| {
                                                        quantities.write().insert(line_id, event.value());
                                                    }
                                                },
                                            }
                                        }
                                        if value.bill_type != "check" {
                                            td {
                                                if let Some(layers) = layer_options().get(&line.sku_id).filter(|layers| !layers.is_empty()) {
                                                    select {
                                                        value: "{selected_layers().get(&line.id).copied().flatten().map(|id| id.to_string()).unwrap_or_default()}",
                                                        onchange: {
                                                            let line_id = line.id;
                                                            move |event| {
                                                                let raw = event.value();
                                                                let chosen = if raw.is_empty() { None } else { raw.parse::<Uuid>().ok() };
                                                                selected_layers.write().insert(line_id, chosen);
                                                            }
                                                        },
                                                        option { value: "", "按仓库策略" }
                                                        for layer in layers {
                                                            option { value: "{layer.id}", "{layer_label(layer)}" }
                                                        }
                                                    }
                                                } else {
                                                    "—"
                                                }
                                            }
                                        }
                                        if value.bill_type == "check" {
                                            td {
                                                {
                                                    let entered = quantities().get(&line.id).cloned().unwrap_or_default();
                                                    let (label, class) = count_difference(&entered, &line.quantity);
                                                    rsx! { span { class: "tag {class}", "{label}" } }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if matches!(value.status.as_str(), "approved" | "executing")
                    && can_operate(&user, &value.bill_type)
                {
                    div { class: "form-grid",
                        label { "过期批次放行"
                            select {
                                value: "{release_expired()}",
                                onchange: move |event| release_expired.set(event.value() == "true"),
                                option { value: "false", "禁止出库（默认）" }
                                option { value: "true", "授权放行" }
                            }
                        }
                        if release_expired() {
                            label { "放行原因（写入审计）"
                                input {
                                    value: "{release_reason}",
                                    placeholder: "必填，例如：临期促销已获负责人批准",
                                    oninput: move |event| release_reason.set(event.value()),
                                }
                            }
                        }
                    }
                }
                div { class: "actions",
                    if value.bill_type == "check"
                        && matches!(value.status.as_str(), "submitted" | "approved")
                        && value.details.iter().all(|line| line.counted_quantity.is_none())
                        && can_operate(&user, &value.bill_type)
                    {
                        button {
                            class: "secondary",
                            disabled: busy(),
                            onclick: move |_| {
                                if busy() { return; }
                                busy.set(true);
                                spawn(async move {
                                    match ApiClient::new().recount_stock_bill(id).await {
                                        Ok(result) => {
                                            revision.set(revision() + 1);
                                            on_notice.call(if result.changes.is_empty() {
                                                "账面快照已是最新，无数量变化".into()
                                            } else {
                                                format!("已重算 {} 行账面快照，变更已写入审计", result.changes.len())
                                            });
                                        }
                                        Err(message) => on_notice.call(message),
                                    }
                                    busy.set(false);
                                });
                            },
                            "重算账面快照"
                        }
                    }
                    if matches!(value.status.as_str(), "executing" | "closed")
                        && user.role == "admin"
                        && can_operate(&user, &value.bill_type)
                        && value.legacy_order_id.is_none()
                    {
                        button {
                            class: "danger",
                            disabled: busy(),
                            onclick: move |_| run_action("reverse-execute", None),
                            "反审核"
                        }
                    }
                    if value.status == "draft" && can_operate(&user, &value.bill_type) {
                        button { class: "primary", disabled: busy(), onclick: move |_| run_action("submit", None), "提交" }
                        button { class: "danger", disabled: busy(), onclick: move |_| run_action("void", None), "作废" }
                    }
                    if value.status == "submitted" && can_operate(&user, &value.bill_type) {
                        button { class: "primary", disabled: busy(), onclick: move |_| run_action("approve", None), "审核" }
                        button { class: "danger", disabled: busy(), onclick: move |_| run_action("void", None), "作废" }
                    }
                    if matches!(value.status.as_str(), "approved" | "executing")
                        && can_operate(&user, &value.bill_type)
                    {
                        button {
                            class: "secondary",
                            disabled: busy(),
                            onclick: move |_| {
                                let lines: Vec<_> = quantities()
                                    .iter()
                                    .filter_map(|(detail_id, quantity)| {
                                        let value = quantity.trim();
                                        if value.is_empty() { return None; }
                                        let cost_layer_id = selected_layers()
                                            .get(&detail_id)
                                            .copied()
                                            .flatten()
                                            .map(|id| id.to_string());
                                        value.parse::<Decimal>().ok().map(|parsed| json!({
                                            "detail_id": detail_id, "quantity": parsed.to_string(),
                                            "cost_layer_id": cost_layer_id,
                                        }))
                                    })
                                    .collect();
                                if lines.is_empty() {
                                    on_notice.call("请输入执行数量".into());
                                    return;
                                }
                                let reason = release_reason().trim().to_string();
                                if release_expired() && reason.is_empty() {
                                    on_notice.call("过期批次放行必须填写原因".into());
                                    return;
                                }
                                run_action("execute", Some(serde_json::json!({
                                    "lines": lines,
                                    "release_expired": release_expired(),
                                    "release_reason": (!reason.is_empty()).then_some(reason),
                                })));
                            },
                            if value.bill_type == "check" { "提交盘点" } else { "执行记账" }
                        }
                    if value.is_in_transit() && matches!(value.status.as_str(), "approved" | "executing")
                        && can_operate(&user, &value.bill_type)
                    {
                        button {
                            class: "primary",
                            disabled: busy(),
                            onclick: move |_| run_receive(false),
                            "确认到货"
                        }
                        button {
                            class: "danger",
                            disabled: busy(),
                            onclick: move |_| run_receive(true),
                            "到货并核销差额"
                        }
                    }
                    if matches!(value.status.as_str(), "approved" | "executing")
                        && can_operate(&user, &value.bill_type)
                        && !value.is_in_transit()
                    {
                        button {
                            class: "ghost",
                            disabled: busy(),
                            onclick: move |_| run_action("execute", Some(serde_json::json!({ "lines": [] }))),
                            "全部剩余执行"
                        }
                    }
                    }
                }
            }
        } else if error().is_none() { div { class: "panel loading", "正在加载…" } }
    }
}

fn layer_label(layer: &CostLayerDto) -> String {
    let batch = if layer.batch_no.is_empty() {
        "无批次"
    } else {
        &layer.batch_no
    };
    format!(
        "第 {} 层 · {} · 余 {} @ {}",
        layer.sequence, batch, layer.quantity, layer.unit_cost
    )
}

fn warehouse_name(warehouses: &[WarehouseDto], id: Option<Uuid>) -> String {
    let Some(id) = id else { return "—".into() };
    warehouses
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.display_name.clone())
        .unwrap_or_else(|| short_id(id))
}

fn employee_name(employees: &[EmployeeDto], id: Uuid) -> String {
    employees
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.name.clone())
        .unwrap_or_else(|| short_id(id))
}

fn sku_label(skus: &[SkuDto], id: Uuid) -> String {
    skus.iter()
        .find(|item| item.id == id)
        .map(|item| format!("{}（{}）", item.sku_code, item.unit_name))
        .unwrap_or_else(|| short_id(id))
}

trait StockBillTransitView {
    fn is_in_transit(&self) -> bool;
}

impl StockBillTransitView for StockBillDto {
    fn is_in_transit(&self) -> bool {
        self.bill_type == "transfer" && self.transit_warehouse_id.is_some()
    }
}

fn remaining_label(line: &StockBillDetailDto) -> String {
    let planned = line.quantity.parse::<Decimal>().unwrap_or(Decimal::ZERO);
    let executed = line
        .executed_quantity
        .parse::<Decimal>()
        .unwrap_or(Decimal::ZERO);
    (planned - executed).max(Decimal::ZERO).to_string()
}

fn count_difference(counted: &str, snapshot: &str) -> (String, &'static str) {
    let Ok(counted) = counted.trim().parse::<Decimal>() else {
        return ("等待有效实盘数".into(), "tag");
    };
    let snapshot = snapshot.parse::<Decimal>().unwrap_or(Decimal::ZERO);
    let difference = (counted - snapshot).normalize();
    if difference > Decimal::ZERO {
        (format!("盘盈 +{difference}"), "tag green")
    } else if difference < Decimal::ZERO {
        (format!("盘亏 {difference}"), "tag red")
    } else {
        ("账实一致".into(), "tag green")
    }
}

fn bill_action(
    id: Uuid,
    action: &'static str,
    body: Option<serde_json::Value>,
    mut busy: Signal<bool>,
    mut revision: Signal<u64>,
    on_notice: EventHandler<String>,
) {
    if busy() {
        return;
    }
    busy.set(true);
    spawn(async move {
        match ApiClient::new().stock_bill_action(id, action, body).await {
            Ok(_) => {
                revision.set(revision() + 1);
                on_notice.call(format!("单据{action}操作成功"));
            }
            Err(message) => on_notice.call(message),
        }
        busy.set(false);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bill_labels_cover_all_states_and_types() {
        assert_eq!(bill_type_label("purchase_in"), "采购入库");
        assert_eq!(bill_type_label("unknown"), "未知类型");
        assert_eq!(bill_status_label("executing"), "执行中");
        assert_eq!(bill_status_class("void"), "tag red");
    }

    #[test]
    fn role_gates_match_backend_service() {
        let inventory = CurrentUser {
            id: Uuid::new_v4(),
            tenant_id: Uuid::new_v4(),
            username: "w".into(),
            display_name: "仓管".into(),
            role: "warehouse".into(),
        };
        let sales = CurrentUser {
            role: "sales".into(),
            ..inventory.clone()
        };
        assert!(can_operate(&inventory, "transfer"));
        assert!(can_operate(&inventory, "purchase_in"));
        assert!(can_operate(&sales, "sale_out"));
        assert!(can_operate(&sales, "return_in"));
        assert!(!can_operate(&sales, "purchase_in"));
        assert!(!can_operate(&sales, "transfer"));
    }

    #[test]
    fn remaining_never_goes_negative() {
        let line = StockBillDetailDto {
            id: Uuid::new_v4(),
            line_no: 1,
            sku_id: Uuid::new_v4(),
            batch_no: String::new(),
            expire_date: None,
            quantity: "8.0000".into(),
            executed_quantity: "10.0000".into(),
            counted_quantity: None,
            direction: None,
            source_detail_id: None,
            unit_price: None,
            amount: None,
            cost_price: None,
            cost_amount: None,
        };
        assert_eq!(remaining_label(&line), "0");
    }

    #[test]
    fn count_difference_explains_gain_loss_and_match() {
        assert_eq!(count_difference("2", "3.0000").0, "盘亏 -1");
        assert_eq!(count_difference("4.5", "3").0, "盘盈 +1.5");
        assert_eq!(count_difference("3.0000", "3").0, "账实一致");
        assert_eq!(count_difference("", "3").0, "等待有效实盘数");
    }
}
