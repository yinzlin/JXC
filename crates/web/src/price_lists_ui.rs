use std::str::FromStr;

use dioxus::prelude::*;
use jxc_contracts::{
    AddPriceListItemRequest, CreatePriceListRequest, CurrentUser, PriceListDto, PriceListItemDto,
    ResolvePriceRequest, ResolvePriceResponse, UpdatePriceListRequest,
};
use rust_decimal::Decimal;

use crate::api::ApiClient;

#[component]
pub(super) fn PriceListsPage(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let admin = user.is_admin();
    let mut lists = use_signal(Vec::<PriceListDto>::new);
    let mut items = use_signal(Vec::<PriceListItemDto>::new);
    let mut selected = use_signal(|| None::<String>);
    let mut resolution = use_signal(|| None::<ResolvePriceResponse>);
    let mut filter_kind = use_signal(String::new);
    let mut code = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut kind = use_signal(|| "sales".to_string());
    let mut priority = use_signal(|| "0".to_string());
    let mut effective_from = use_signal(String::new);
    let mut item_sku = use_signal(String::new);
    let mut item_price = use_signal(String::new);
    let mut resolve_sku = use_signal(String::new);
    let mut resolve_partner = use_signal(String::new);
    let mut resolve_price = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut revision = use_signal(|| 0_u64);

    use_effect(move || {
        let _ = revision();
        let filter = filter_kind();
        spawn(async move {
            match ApiClient::new()
                .price_lists(
                    if filter.trim().is_empty() {
                        None
                    } else {
                        Some(&filter)
                    },
                    None,
                )
                .await
            {
                Ok(page) => lists.set(page.items),
                Err(message) => {
                    lists.set(Vec::new());
                    error.set(Some(message));
                }
            }
        });
    });

    let mut reload = move || revision.set(revision() + 1);

    let mut load_items = move |id: String| {
        selected.set(Some(id.clone()));
        resolution.set(None);
        spawn(async move {
            match ApiClient::new().price_list_items(&id).await {
                Ok(rows) => items.set(rows),
                Err(message) => error.set(Some(message)),
            }
        });
    };

    let mut toggle_active = move |list: PriceListDto| {
        busy.set(true);
        error.set(None);
        spawn(async move {
            let request = UpdatePriceListRequest {
                name: list.name,
                partner_id: list.partner_id,
                partner_role: list.partner_role,
                channel: list.channel,
                priority: list.priority,
                effective_from: list.effective_from,
                effective_to: list.effective_to,
                remark: list.remark,
                active: !list.active,
            };
            match ApiClient::new().update_price_list(&list.id, request).await {
                Ok(_) => on_notice.call("价格表状态已更新".into()),
                Err(message) => error.set(Some(message)),
            }
            busy.set(false);
            revision.set(revision() + 1);
        });
    };

    rsx! {
        div { class: "panel price-lists",
            div { class: "panel-header",
                div {
                    h3 { "价格表" }
                    span { class: "muted", "按往来单位/角色/渠道、优先级与生效期取价；订单保存命中来源快照" }
                }
                button { class: "ghost", disabled: busy(), onclick: move |_| reload(), "刷新" }
            }
            div { class: "form-grid",
                label { "类型筛选"
                    select {
                        value: "{filter_kind}",
                        oninput: move |event| filter_kind.set(event.value()),
                        option { value: "", "全部" }
                        option { value: "purchase", "进价" }
                        option { value: "sales", "售价" }
                    }
                }
            }
            if let Some(message) = error() {
                div { class: "alert error", "{message}" }
            }
            if admin {
                form {
                    class: "form-grid",
                    onsubmit: move |event| {
                        event.prevent_default();
                        if code().trim().is_empty() || name().trim().is_empty() || effective_from().trim().is_empty() {
                            error.set(Some("编码、名称和生效日期必须填写".into()));
                            return;
                        }
                        let Ok(priority) = priority().parse::<i32>() else {
                            error.set(Some("优先级必须为整数".into()));
                            return;
                        };
                        let request = CreatePriceListRequest {
                            code: code(),
                            name: name(),
                            kind: kind(),
                            partner_id: None,
                            partner_role: None,
                            channel: None,
                            priority,
                            effective_from: effective_from(),
                            effective_to: None,
                            remark: None,
                        };
                        busy.set(true);
                        error.set(None);
                        spawn(async move {
                            match ApiClient::new().create_price_list(request).await {
                                Ok(_) => {
                                    on_notice.call("价格表已创建".into());
                                    revision.set(revision() + 1);
                                }
                                Err(message) => error.set(Some(message)),
                            }
                            busy.set(false);
                        });
                    },
                    label { "编码" input { value: "{code}", oninput: move |e| code.set(e.value()) } }
                    label { "名称" input { value: "{name}", oninput: move |e| name.set(e.value()) } }
                    label { "类型"
                        select {
                            value: "{kind}",
                            oninput: move |e| kind.set(e.value()),
                            option { value: "purchase", "进价" }
                            option { value: "sales", "售价" }
                        }
                    }
                    label { "优先级" input { value: "{priority}", oninput: move |e| priority.set(e.value()) } }
                    label { "生效日期" input { r#type: "date", value: "{effective_from}", oninput: move |e| effective_from.set(e.value()) } }
                    div { class: "form-actions", button { class: "primary", disabled: busy(), "创建价格表" } }
                }
            }
            div { class: "table-wrap", table {
                thead { tr {
                    th { "编码" } th { "名称" } th { "类型" } th { "优先级" }
                    th { "生效期" } th { "状态" } th { "操作" }
                } }
                tbody {
                    for list in lists() {
                        tr { key: "{list.id}",
                            td { "{list.code}" }
                            td { "{list.name}" }
                            td { "{list.kind}" }
                            td { "{list.priority}" }
                            td {
                                span { "{list.effective_from}" }
                                if let Some(ref to) = list.effective_to { span { " → {to}" } }
                            }
                            td { if list.active { "启用" } else { "停用" } }
                            td {
                                button { class: "ghost", onclick: {
                                    let id = list.id.clone();
                                    move |_| load_items(id.clone())
                                }, "明细/取价" }
                                if admin {
                                    button { class: "ghost", disabled: busy(), onclick: {
                                        let item = list.clone();
                                        move |_| toggle_active(item.clone())
                                    }, "启停" }
                                    button { class: "ghost", disabled: busy(), onclick: {
                                        let id = list.id.clone();
                                        move |_| {
                                            let id = id.clone();
                                            busy.set(true);
                                            spawn(async move {
                                                match ApiClient::new().delete_price_list(&id).await {
                                                    Ok(_) => { on_notice.call("价格表已删除".into()); revision.set(revision() + 1); }
                                                    Err(message) => error.set(Some(message)),
                                                }
                                                busy.set(false);
                                            });
                                        }
                                    }, "删除" }
                                }
                            }
                        }
                    }
                }
            } }
            if let Some(id) = selected() {
                section { class: "panel",
                    h4 { "价格明细与取价" }
                    div { class: "table-wrap", table {
                        thead { tr { th { "SKU" } th { "价格" } th { "操作" } } }
                        tbody {
                            for item in items() {
                                tr { key: "{item.id}",
                                    td { "{item.sku_id}" }
                                    td { "{item.price}" }
                                    td {
                                        if admin {
                                            button { class: "ghost", disabled: busy(), onclick: {
                                                let list_id = id.clone();
                                                let item_id = item.id.clone();
                                                move |_| {
                                                    busy.set(true);
                                                    let list_id = list_id.clone();
                                                    let item_id = item_id.clone();
                                                    spawn(async move {
                                                        match ApiClient::new().delete_price_list_item(&list_id, &item_id).await {
                                                            Ok(_) => { on_notice.call("明细已删除".into()); load_items(list_id); }
                                                            Err(message) => error.set(Some(message)),
                                                        }
                                                        busy.set(false);
                                                    });
                                                }
                                            }, "删除" }
                                        }
                                    }
                                }
                            }
                        }
                    } }
                    if admin {
                        form {
                            class: "form-grid",
                            onsubmit: move |event| {
                                event.prevent_default();
                                let Ok(price) = Decimal::from_str(&item_price()) else {
                                    error.set(Some("价格必须为十进制数".into()));
                                    return;
                                };
                                let list_id = id.clone();
                                busy.set(true);
                                spawn(async move {
                                    match ApiClient::new().add_price_list_item(&list_id, AddPriceListItemRequest {
                                        sku_id: item_sku(),
                                        price,
                                    }).await {
                                        Ok(_) => { on_notice.call("明细已添加".into()); load_items(list_id); }
                                        Err(message) => error.set(Some(message)),
                                    }
                                    busy.set(false);
                                });
                            },
                            label { "SKU ID" input { value: "{item_sku}", oninput: move |e| item_sku.set(e.value()) } }
                            label { "价格" input { value: "{item_price}", oninput: move |e| item_price.set(e.value()) } }
                            div { class: "form-actions", button { class: "primary", disabled: busy(), "添加明细" } }
                        }
                    }
                    form {
                        class: "form-grid",
                        onsubmit: move |event| {
                            event.prevent_default();
                            let Ok(requested_price) = Decimal::from_str(&resolve_price()) else {
                                error.set(Some("输入价必须为十进制数".into()));
                                return;
                            };
                            let (kind_val, sku, partner) = (kind(), resolve_sku(), resolve_partner());
                            spawn(async move {
                                match ApiClient::new().resolve_price(ResolvePriceRequest {
                                    kind: kind_val,
                                    sku_id: sku,
                                    partner_id: partner,
                                    partner_role: String::new(),
                                    channel: None,
                                    at: None,
                                    requested_price,
                                }).await {
                                    Ok(result) => resolution.set(Some(result)),
                                    Err(message) => error.set(Some(message)),
                                }
                            });
                        },
                        label { "取价 SKU ID" input { value: "{resolve_sku}", oninput: move |e| resolve_sku.set(e.value()) } }
                        label { "往来单位 ID" input { value: "{resolve_partner}", oninput: move |e| resolve_partner.set(e.value()) } }
                        label { "输入价" input { value: "{resolve_price}", oninput: move |e| resolve_price.set(e.value()) } }
                        div { class: "form-actions", button { class: "secondary", "试算取价" } }
                    }
                    if let Some(result) = resolution() {
                        div { class: "alert success",
                            "命中 {result.price_list_code.clone().unwrap_or_default()}：{result.price}（来源 {result.source} / {result.rule}）"
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_decimal_parsing_rejects_garbage() {
        assert!(Decimal::from_str("12.3456").is_ok());
        assert!(Decimal::from_str("not-a-price").is_err());
    }
}
