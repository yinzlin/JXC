use chrono::{NaiveDate, Utc};
use dioxus::prelude::*;
use jxc_contracts::*;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::api::ApiClient;

#[derive(Clone)]
struct StockDraft {
    warehouse_id: String,
    product_id: String,
    sku_id: String,
    batch_no: String,
    expire_date: String,
    quantity: String,
    unit_cost: String,
    note: String,
}

#[derive(Clone)]
struct BalanceDraft {
    kind: OpeningBalanceKind,
    partner_id: String,
    amount: String,
    note: String,
}

#[component]
pub fn OpeningPage(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let mut opening = use_signal(|| None::<OpeningInitializationDto>);
    let mut products = use_signal(Vec::<ProductDto>::new);
    let mut warehouses = use_signal(Vec::<WarehouseDto>::new);
    let mut partners = use_signal(Vec::<PartnerDto>::new);
    let mut skus = use_signal(Vec::<SkuDto>::new);
    let mut bindings = use_signal(Vec::<ProductSkuBindingDto>::new);
    let mut loading = use_signal(|| true);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let revision = use_signal(|| 0_u64);
    let mut initialization_date = use_signal(|| Utc::now().date_naive().to_string());
    let mut note = use_signal(String::new);
    let mut stock_lines = use_signal(Vec::<StockDraft>::new);
    let mut balance_lines = use_signal(Vec::<BalanceDraft>::new);
    let admin = user.is_admin();

    use_effect(move || {
        let _ = revision();
        loading.set(true);
        error.set(None);
        spawn(async move {
            let api = ApiClient::new();
            let result = async {
                let opening = api.opening_initialization().await?;
                let products = api.products("").await?.items;
                let warehouses = api.warehouses("").await?.items;
                let partners = api.partners("").await?.items;
                let skus = api.skus().await?;
                let bindings = api.product_sku_bindings().await?;
                Ok::<_, String>((opening, products, warehouses, partners, skus, bindings))
            }
            .await;
            match result {
                Ok((
                    opening_value,
                    product_items,
                    warehouse_items,
                    partner_items,
                    sku_items,
                    binding_items,
                )) => {
                    opening.set(opening_value);
                    products.set(product_items);
                    warehouses.set(warehouse_items);
                    partners.set(partner_items);
                    skus.set(sku_items);
                    bindings.set(binding_items);
                }
                Err(message) => error.set(Some(message)),
            }
            loading.set(false);
        });
    });

    let submit = move |event: Event<FormData>| {
        event.prevent_default();
        if busy() {
            return;
        }
        let date = match NaiveDate::parse_from_str(initialization_date().trim(), "%Y-%m-%d") {
            Ok(value) => value,
            Err(_) => {
                error.set(Some("期初日期格式应为 YYYY-MM-DD".into()));
                return;
            }
        };
        let stock_lines = match parse_stock_lines(&stock_lines()) {
            Ok(value) => value,
            Err(message) => {
                error.set(Some(message));
                return;
            }
        };
        let balance_lines = match parse_balance_lines(&balance_lines()) {
            Ok(value) => value,
            Err(message) => {
                error.set(Some(message));
                return;
            }
        };
        let request = InitializeOpeningRequest {
            initialization_date: date,
            stock_lines,
            balance_lines,
            note: crate::catalog_ui::optional(note()),
        };
        busy.set(true);
        error.set(None);
        spawn(async move {
            match ApiClient::new().initialize_opening(request).await {
                Ok(value) => {
                    opening.set(Some(value));
                    on_notice.call("期初初始化已完成".into());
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
                    h3 { "期初初始化" }
                    span { class: "muted", "每个租户仅可完成一次；数量与成本单价均按商品基准单位填写" }
                }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            if loading() {
                div { class: "panel loading", "正在加载期初数据…" }
            } else if let Some(value) = opening() {
                OpeningSummary {
                    value,
                    products: products(),
                    warehouses: warehouses(),
                    partners: partners(),
                    skus: skus(),
                }
            } else if !admin {
                div { class: "panel empty", "当前租户尚未执行期初初始化，请联系管理员完成。" }
            } else {
                form { class: "panel", onsubmit: submit,
                    div { class: "panel-header",
                        div {
                            h3 { "录入期初数据" }
                            span { class: "muted", "保存后将同时建立期初档案、库存余额与库存流水" }
                        }
                        span { class: "tag amber", "一次性操作" }
                    }
                    div { class: "form-grid",
                        label { "期初日期" input { r#type: "date", value: "{initialization_date}", oninput: move |event| initialization_date.set(event.value()) } }
                        label { "总体备注" input { value: "{note}", oninput: move |event| note.set(event.value()) } }
                    }
                    div { class: "panel-header opening-section-header",
                        div {
                            h3 { "期初库存" }
                            span { class: "muted", "仓库 + 存货/SKU + 批次/效期 + 基准单位数量 + 成本单价" }
                        }
                        button {
                            r#type: "button",
                            class: "secondary",
                            disabled: products().is_empty() || warehouses().is_empty(),
                            onclick: move |_| {
                                let mut next = stock_lines();
                                let product_id = products().first().map(|item| item.id).unwrap_or_default();
                                next.push(StockDraft {
                                    warehouse_id: warehouses().first().map(|item| item.id.to_string()).unwrap_or_default(),
                                    sku_id: bound_sku_ids(&bindings(), product_id)
                                        .first()
                                        .map(ToString::to_string)
                                        .unwrap_or_default(),
                                    product_id: product_id.to_string(),
                                    batch_no: String::new(),
                                    expire_date: String::new(),
                                    quantity: String::new(),
                                    unit_cost: String::new(),
                                    note: String::new(),
                                });
                                stock_lines.set(next);
                            },
                            "添加库存行"
                        }
                    }
                    if products().is_empty() || warehouses().is_empty() {
                        div { class: "alert error", "请先维护至少一个启用商品和启用仓库，再录入期初库存。" }
                    }
                    div { class: "opening-lines",
                        for (index, line) in stock_lines().iter().cloned().enumerate() {
                            div { class: "opening-line", key: "stock-{index}",
                                label { "仓库"
                                    select { value: "{line.warehouse_id}", onchange: move |event| { let mut next = stock_lines(); next[index].warehouse_id = event.value(); stock_lines.set(next); },
                                        for warehouse in warehouses().into_iter().filter(|item| item.active) {
                                            option { key: "{warehouse.id}", value: "{warehouse.id}", "{warehouse.code} · {warehouse.display_name}" }
                                        }
                                    }
                                }
                                label { "商品"
                                    select { value: "{line.product_id}", onchange: move |event| {
                                        let mut next = stock_lines();
                                        next[index].product_id = event.value();
                                        if let Ok(product_id) = next[index].product_id.parse::<Uuid>() {
                                            next[index].sku_id = bound_sku_ids(&bindings(), product_id)
                                                .first().map(ToString::to_string).unwrap_or_default();
                                        }
                                        stock_lines.set(next);
                                    },
                                        for product in products().into_iter().filter(|item| item.active) {
                                            option { key: "{product.id}", value: "{product.id}", "{product.sku} · {product.display_name}（{product.unit}）" }
                                        }
                                    }
                                }
                                label { "SKU"
                                    select { value: "{line.sku_id}", onchange: move |event| { let mut next = stock_lines(); next[index].sku_id = event.value(); stock_lines.set(next); },
                                        option { value: "", "由商品绑定自动解析" }
                                        for sku_id in bound_sku_ids(&bindings(), line.product_id.parse::<Uuid>().unwrap_or_default()) {
                                            option { key: "{sku_id}", value: "{sku_id}", "{sku_label(&skus(), sku_id)}" }
                                        }
                                    }
                                }
                                label { "批次号" input { value: "{line.batch_no}", oninput: move |event| { let mut next = stock_lines(); next[index].batch_no = event.value(); stock_lines.set(next); } } }
                                label { "效期" input { r#type: "date", value: "{line.expire_date}", oninput: move |event| { let mut next = stock_lines(); next[index].expire_date = event.value(); stock_lines.set(next); } } }
                                label { "数量" input { value: "{line.quantity}", oninput: move |event| { let mut next = stock_lines(); next[index].quantity = event.value(); stock_lines.set(next); } } }
                                label { "成本单价" input { value: "{line.unit_cost}", oninput: move |event| { let mut next = stock_lines(); next[index].unit_cost = event.value(); stock_lines.set(next); } } }
                                label { "备注" input { value: "{line.note}", oninput: move |event| { let mut next = stock_lines(); next[index].note = event.value(); stock_lines.set(next); } } }
                                button { r#type: "button", class: "ghost", onclick: move |_| { let mut next = stock_lines(); next.remove(index); stock_lines.set(next); }, "移除" }
                            }
                        }
                    }
                    div { class: "panel-header opening-section-header",
                        div {
                            h3 { "期初应收应付与预收预付" }
                            span { class: "muted", "金额填写正数，方向由余额类型表达" }
                        }
                        button {
                            r#type: "button",
                            class: "secondary",
                            disabled: partners().is_empty(),
                            onclick: move |_| {
                                let mut next = balance_lines();
                                next.push(BalanceDraft {
                                    kind: OpeningBalanceKind::Receivable,
                                    partner_id: partners().first().map(|item| item.id.to_string()).unwrap_or_default(),
                                    amount: String::new(),
                                    note: String::new(),
                                });
                                balance_lines.set(next);
                            },
                            "添加余额行"
                        }
                    }
                    if partners().is_empty() {
                        div { class: "alert error", "请先维护往来单位，再录入期初应收应付。" }
                    }
                    div { class: "opening-lines",
                        for (index, line) in balance_lines().iter().cloned().enumerate() {
                            div { class: "opening-line balance-line", key: "balance-{index}",
                                label { "余额类型"
                                    select { value: "{line.kind.as_str()}", onchange: move |event| { let mut next = balance_lines(); next[index].kind = OpeningBalanceKind::parse(&event.value()).unwrap_or(OpeningBalanceKind::Receivable); next[index].partner_id = String::new(); balance_lines.set(next); },
                                        for kind in OpeningBalanceKind::ALL { option { value: "{kind.as_str()}", "{opening_kind_label(kind)}" } }
                                    }
                                }
                                label { "往来单位"
                                    select { value: "{line.partner_id}", onchange: move |event| { let mut next = balance_lines(); next[index].partner_id = event.value(); balance_lines.set(next); },
                                        option { value: "", "请选择" }
                                        for partner in partners().into_iter().filter(|item| item.active && item.roles.iter().any(|role| role == line.kind.required_partner_role().as_str())) {
                                            option { key: "{partner.id}", value: "{partner.id}", "{partner.code} · {partner.display_name}" }
                                        }
                                    }
                                }
                                label { "金额" input { value: "{line.amount}", oninput: move |event| { let mut next = balance_lines(); next[index].amount = event.value(); balance_lines.set(next); } } }
                                label { "备注" input { value: "{line.note}", oninput: move |event| { let mut next = balance_lines(); next[index].note = event.value(); balance_lines.set(next); } } }
                                button { r#type: "button", class: "ghost", onclick: move |_| { let mut next = balance_lines(); next.remove(index); balance_lines.set(next); }, "移除" }
                            }
                        }
                    }
                    div { class: "alert error",
                        "请确认商品、仓库、往来单位和金额无误。期初初始化完成后不能通过本页面重复录入。"
                    }
                    div { class: "form-actions",
                        button { class: "primary", disabled: busy(), if busy() { "正在初始化…" } else { "确认并完成期初初始化" } }
                    }
                }
            }
        }
    }
}

#[component]
fn OpeningSummary(
    value: OpeningInitializationDto,
    products: Vec<ProductDto>,
    warehouses: Vec<WarehouseDto>,
    partners: Vec<PartnerDto>,
    skus: Vec<SkuDto>,
) -> Element {
    rsx! {
        div { class: "panel",
            div { class: "panel-header",
                div {
                    h3 { "期初初始化已完成" }
                    span { class: "muted", "日期：{value.initialization_date}；库存成本合计：{value.total_stock_cost}" }
                }
                span { class: "tag green", "只读" }
            }
            if let Some(note) = value.note { p { class: "muted", "备注：{note}" } }
            h3 { "期初库存明细" }
            div { class: "table-wrap", table {
                thead { tr { th { "仓库" } th { "商品/SKU" } th { "批次" } th { "效期" } th { "数量" } th { "成本单价" } th { "成本金额" } th { "备注" } } }
                tbody {
                    for line in value.stock_lines.iter().cloned() {
                        tr { key: "{line.id}",
                            td { {warehouse_name(&warehouses, line.warehouse_id)} }
                            td { {opening_sku_name(&products, &skus, line.product_id, line.sku_id)} }
                            td { {if line.batch_no.is_empty() { "—".into() } else { line.batch_no.clone() }} }
                            td { {line.expire_date.map(|date| date.to_string()).unwrap_or_else(|| "—".into())} }
                            td { "{line.quantity}" }
                            td { "{line.unit_cost}" }
                            td { "{line.total_cost}" }
                            td { {line.note.unwrap_or_else(|| "—".into())} }
                        }
                    }
                }
            } }
            if value.stock_lines.is_empty() { div { class: "empty", "无期初库存明细。" } }
            h3 { "期初余额明细" }
            div { class: "table-wrap", table {
                thead { tr { th { "类型" } th { "往来单位" } th { "金额" } th { "备注" } } }
                tbody {
                    for line in value.balance_lines.iter().cloned() {
                        tr { key: "{line.id}",
                            td { "{opening_kind_label(line.kind)}" }
                            td { {partner_name(&partners, line.partner_id)} }
                            td { "{line.amount}" }
                            td { {line.note.unwrap_or_else(|| "—".into())} }
                        }
                    }
                }
            } }
            if value.balance_lines.is_empty() { div { class: "empty", "无期初余额明细。" } }
        }
    }
}

fn parse_stock_lines(drafts: &[StockDraft]) -> Result<Vec<OpeningStockLineRequest>, String> {
    drafts
        .iter()
        .map(|line| {
            let warehouse_id = line
                .warehouse_id
                .trim()
                .parse::<Uuid>()
                .map_err(|_| "请选择期初仓库".to_string())?;
            let product_id = line
                .product_id
                .trim()
                .parse::<Uuid>()
                .map_err(|_| "请选择期初商品".to_string())?;
            let sku_id = if line.sku_id.trim().is_empty() {
                None
            } else {
                Some(
                    line.sku_id
                        .trim()
                        .parse::<Uuid>()
                        .map_err(|_| "期初 SKU 格式无效".to_string())?,
                )
            };
            let expire_date = if line.expire_date.trim().is_empty() {
                None
            } else {
                Some(
                    NaiveDate::parse_from_str(line.expire_date.trim(), "%Y-%m-%d")
                        .map_err(|_| "期初效期格式应为 YYYY-MM-DD".to_string())?,
                )
            };
            let quantity = line
                .quantity
                .trim()
                .parse::<Decimal>()
                .map_err(|_| "期初数量格式无效".to_string())?;
            let unit_cost = line
                .unit_cost
                .trim()
                .parse::<Decimal>()
                .map_err(|_| "期初成本单价格式无效".to_string())?;
            if quantity <= Decimal::ZERO {
                return Err("期初库存数量必须大于 0".into());
            }
            if unit_cost < Decimal::ZERO {
                return Err("期初成本单价不能小于 0".into());
            }
            Ok(OpeningStockLineRequest {
                warehouse_id,
                product_id,
                sku_id,
                batch_no: crate::catalog_ui::optional(line.batch_no.clone()),
                expire_date,
                quantity,
                unit_cost,
                note: crate::catalog_ui::optional(line.note.clone()),
            })
        })
        .collect()
}

fn parse_balance_lines(drafts: &[BalanceDraft]) -> Result<Vec<OpeningBalanceLineRequest>, String> {
    drafts
        .iter()
        .map(|line| {
            let partner_id = line
                .partner_id
                .trim()
                .parse::<Uuid>()
                .map_err(|_| "请选择期初往来单位".to_string())?;
            let amount = line
                .amount
                .trim()
                .parse::<Decimal>()
                .map_err(|_| "期初余额金额格式无效".to_string())?;
            if amount < Decimal::ZERO {
                return Err("期初余额金额不能小于 0".into());
            }
            Ok(OpeningBalanceLineRequest {
                kind: line.kind,
                partner_id,
                amount,
                note: crate::catalog_ui::optional(line.note.clone()),
            })
        })
        .collect()
}

fn bound_sku_ids(bindings: &[ProductSkuBindingDto], product_id: Uuid) -> Vec<Uuid> {
    bindings
        .iter()
        .filter(|binding| binding.product_id == product_id)
        .map(|binding| binding.sku_id)
        .collect()
}

fn sku_label(skus: &[SkuDto], sku_id: Uuid) -> String {
    skus.iter()
        .find(|sku| sku.id == sku_id)
        .map(|sku| format!("{} · {}", sku.sku_code, sku.unit_name))
        .unwrap_or_else(|| sku_id.to_string())
}

fn opening_sku_name(
    products: &[ProductDto],
    skus: &[SkuDto],
    product_id: Uuid,
    sku_id: Option<Uuid>,
) -> String {
    let product = product_name(products, product_id);
    match sku_id {
        Some(id) => format!("{} / {}", product, sku_label(skus, id)),
        None => product,
    }
}

fn opening_kind_label(kind: OpeningBalanceKind) -> &'static str {
    match kind {
        OpeningBalanceKind::Receivable => "期初应收",
        OpeningBalanceKind::Payable => "期初应付",
        OpeningBalanceKind::CustomerAdvance => "期初预收",
        OpeningBalanceKind::SupplierAdvance => "期初预付",
    }
}

fn warehouse_name(warehouses: &[WarehouseDto], id: Uuid) -> String {
    warehouses
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.display_name.clone())
        .unwrap_or_else(|| id.to_string())
}

fn product_name(products: &[ProductDto], id: Uuid) -> String {
    products
        .iter()
        .find(|item| item.id == id)
        .map(|item| format!("{} · {}", item.sku, item.display_name))
        .unwrap_or_else(|| id.to_string())
}

fn partner_name(partners: &[PartnerDto], id: Uuid) -> String {
    partners
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.display_name.clone())
        .unwrap_or_else(|| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> StockDraft {
        StockDraft {
            warehouse_id: Uuid::now_v7().to_string(),
            product_id: Uuid::now_v7().to_string(),
            sku_id: Uuid::now_v7().to_string(),
            batch_no: "B-2026-01".into(),
            expire_date: "2027-01-31".into(),
            quantity: "12".into(),
            unit_cost: "3.50".into(),
            note: "期初结存".into(),
        }
    }

    #[test]
    fn parse_stock_lines_keeps_sku_batch_and_expiry() {
        let line = parse_stock_lines(&[draft()]).unwrap();
        assert!(line[0].sku_id.is_some());
        assert_eq!(line[0].batch_no.as_deref(), Some("B-2026-01"));
        assert_eq!(
            line[0].expire_date,
            Some(NaiveDate::from_ymd_opt(2027, 1, 31).unwrap())
        );
    }

    #[test]
    fn parse_stock_lines_rejects_invalid_expiry() {
        let mut line = draft();
        line.expire_date = "2027/01/31".into();
        assert!(parse_stock_lines(&[line]).is_err());
    }

    #[test]
    fn parse_stock_lines_allows_blank_dimensions() {
        let mut line = draft();
        line.sku_id.clear();
        line.batch_no.clear();
        line.expire_date.clear();
        let parsed = parse_stock_lines(&[line]).unwrap();
        assert_eq!(parsed[0].sku_id, None);
        assert_eq!(parsed[0].batch_no, None);
        assert_eq!(parsed[0].expire_date, None);
    }
}
