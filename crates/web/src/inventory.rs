use dioxus::prelude::*;
use jxc_contracts::*;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::{api::ApiClient, layout::Pagination};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InventoryTab {
    Balances,
    Movements,
}

#[component]
pub fn InventoryPage(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let mut tab = use_signal(|| InventoryTab::Balances);
    let mut revision = use_signal(|| 0_u64);
    let mut balances = use_signal(Vec::<StockBalanceDto>::new);
    let mut movements = use_signal(Vec::<StockMovementDto>::new);
    let mut products = use_signal(Vec::<ProductDto>::new);
    let mut warehouses = use_signal(Vec::<WarehouseDto>::new);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut show_adjust = use_signal(|| false);
    let mut offset = use_signal(|| 0_i64);
    let mut balance_total = use_signal(|| 0_i64);
    let mut movement_total = use_signal(|| 0_i64);

    use_effect(move || {
        let _ = revision();
        let _ = tab();
        let offset = offset();
        loading.set(true);
        error.set(None);
        spawn(async move {
            let api = ApiClient::new();
            if let Err(message) = api.balances_page(20, offset).await.map(|page| {
                balance_total.set(page.total);
                balances.set(page.items)
            }) {
                error.set(Some(message));
                loading.set(false);
                return;
            }
            if let Err(message) = api.movements_page(20, offset).await.map(|page| {
                movement_total.set(page.total);
                movements.set(page.items)
            }) {
                error.set(Some(message));
            }
            if let Ok(page) = api.products("").await {
                products.set(page.items);
            }
            if let Ok(page) = api.warehouses("").await {
                warehouses.set(page.items);
            }
            loading.set(false);
        });
    });

    rsx! {
        div { class: "panel-header",
            div {
                h3 { "库存余额与台账" }
                span { class: "muted", "余额直接读取汇总表，台账按时间倒序分页" }
            }
            if user.can_manage_inventory() {
                button { class: "primary", onclick: move |_| show_adjust.set(true), "库存调整" }
            }
        }
        if show_adjust() {
            AdjustForm {
                products: products(),
                warehouses: warehouses(),
                on_saved: move |_| {
                    show_adjust.set(false);
                    revision.set(revision() + 1);
                    on_notice.call("库存调整成功，台账已记录".into());
                },
            }
        }
        div { class: "tabs",
            button { class: if tab() == InventoryTab::Balances { "active" } else { "" }, onclick: move |_| { tab.set(InventoryTab::Balances); offset.set(0); }, "库存余额" }
            button { class: if tab() == InventoryTab::Movements { "active" } else { "" }, onclick: move |_| { tab.set(InventoryTab::Movements); offset.set(0); }, "库存台账" }
        }
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        if loading() {
            div { class: "panel loading", "正在加载…" }
        } else if tab() == InventoryTab::Balances {
            div { class: "table-wrap",
                table {
                    thead { tr { th { "商品" } th { "仓库" } th { "可用库存" } th { "更新时间" } } }
                    tbody {
                        for item in balances() {
                            tr { key: "{item.product_id}-{item.warehouse_id}",
                                td { strong { {product_name(&products(), item.product_id)} } }
                                td { {warehouse_name(&warehouses(), item.warehouse_id)} }
                                td { span { class: if item.quantity < Decimal::ZERO { "tag red" } else { "tag green" }, "{item.quantity}" } }
                                td { {item.updated_at.format("%Y-%m-%d %H:%M:%S").to_string()} }
                            }
                        }
                    }
                }
                if balances().is_empty() { div { class: "empty", "暂无库存余额。完成采购入库后会自动生成。" } }
            }
            Pagination { total: balance_total(), offset: offset(), limit: 20, on_change: move |value| offset.set(value) }
        } else {
            div { class: "table-wrap",
                table {
                    thead { tr { th { "时间" } th { "商品" } th { "仓库" } th { "类型" } th { "变动" } th { "变动后" } th { "关联单据" } th { "备注" } } }
                    tbody {
                        for item in movements() {
                            tr { key: "{item.id}",
                                td { {item.created_at.format("%Y-%m-%d %H:%M:%S").to_string()} }
                                td { {product_name(&products(), item.product_id)} }
                                td { {warehouse_name(&warehouses(), item.warehouse_id)} }
                                td { {movement_label(&item.movement_type)} }
                                td { class: if item.quantity >= Decimal::ZERO { "tag green" } else { "tag red" }, "{item.quantity}" }
                                td { "{item.balance_after}" }
                                td { "{item.reference_type} · {crate::app::short_id(Uuid::parse_str(&item.reference_id).unwrap_or_default())}" }
                                td { {item.note.clone().unwrap_or_else(|| "—".into())} }
                            }
                        }
                    }
                }
                if movements().is_empty() { div { class: "empty", "暂无库存流水。" } }
            }
            Pagination { total: movement_total(), offset: offset(), limit: 20, on_change: move |value| offset.set(value) }
        }
    }
}

#[component]
fn AdjustForm(
    products: Vec<ProductDto>,
    warehouses: Vec<WarehouseDto>,
    on_saved: EventHandler<()>,
) -> Element {
    let mut warehouse_id = use_signal(String::new);
    let mut product_id = use_signal(String::new);
    let mut quantity = use_signal(String::new);
    let mut note = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);

    rsx! {
        form {
            class: "panel",
            onsubmit: move |event: Event<FormData>| {
                event.prevent_default();
                let quantity = match quantity().parse::<Decimal>() {
                    Ok(value) if value != Decimal::ZERO => value,
                    _ => { error.set(Some("调整数量必须是非零定点数".into())); return; }
                };
                let (Ok(warehouse_id), Ok(product_id)) = (warehouse_id().parse::<Uuid>(), product_id().parse::<Uuid>()) else {
                    error.set(Some("请选择仓库和商品".into()));
                    return;
                };
                let request = AdjustStockRequest {
                    warehouse_id, product_id, quantity,
                    note: (!note().trim().is_empty()).then(|| note().trim().to_string()),
                };
                busy.set(true);
                spawn(async move {
                    match ApiClient::new().adjust_stock(request).await {
                        Ok(_) => on_saved.call(()),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            h3 { "库存调整" }
            p { class: "muted", "正数表示入库，负数表示出库。调整与库存台账在同一事务中提交。" }
            div { class: "form-grid",
                label { "仓库"
                    select { value: "{warehouse_id}", onchange: move |e| warehouse_id.set(e.value()),
                        option { value: "", "请选择" }
                        for item in warehouses.clone() { option { key: "{item.id}", value: "{item.id}", "{item.name}" } }
                    }
                }
                label { "商品"
                    select { value: "{product_id}", onchange: move |e| product_id.set(e.value()),
                        option { value: "", "请选择" }
                        for item in products.clone() { option { key: "{item.id}", value: "{item.id}", "{item.name}（{item.sku}）" } }
                    }
                }
                label { "调整数量" input { placeholder: "例如 10 或 -2", value: "{quantity}", oninput: move |e| quantity.set(e.value()) } }
                label { "备注" input { value: "{note}", oninput: move |e| note.set(e.value()) } }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions", button { class: "primary", disabled: busy(), "确认调整" } }
        }
    }
}

fn product_name(products: &[ProductDto], id: Uuid) -> String {
    products
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.name.clone())
        .unwrap_or_else(|| crate::app::short_id(id))
}

fn warehouse_name(warehouses: &[WarehouseDto], id: Uuid) -> String {
    warehouses
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.name.clone())
        .unwrap_or_else(|| crate::app::short_id(id))
}

fn movement_label(kind: &str) -> String {
    match kind {
        "purchase_receipt" => "采购入库".into(),
        "sales_shipment" => "销售出库".into(),
        "adjustment" => "库存调整".into(),
        _ => kind.to_string(),
    }
}
