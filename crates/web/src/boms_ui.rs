use std::str::FromStr;

use dioxus::prelude::*;
use jxc_contracts::{
    AddBomItemRequest, BomDto, BomItemDto, CreateBomRequest, CurrentUser, UpdateBomRequest,
};
use rust_decimal::Decimal;

use crate::api::ApiClient;

#[component]
pub(super) fn BomsPage(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let admin = user.is_admin();
    let mut boms = use_signal(Vec::<BomDto>::new);
    let mut items = use_signal(Vec::<BomItemDto>::new);
    let mut selected = use_signal(|| None::<String>);
    let mut goods_filter = use_signal(String::new);
    let mut goods_id = use_signal(String::new);
    let mut version = use_signal(|| "v1".to_string());
    let mut is_default = use_signal(|| false);
    let mut effective_from = use_signal(String::new);
    let mut material_id = use_signal(String::new);
    let mut quantity = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut revision = use_signal(|| 0_u64);

    use_effect(move || {
        let _ = revision();
        let filter = goods_filter();
        spawn(async move {
            match ApiClient::new()
                .boms(
                    if filter.trim().is_empty() {
                        None
                    } else {
                        Some(&filter)
                    },
                    None,
                )
                .await
            {
                Ok(page) => boms.set(page.items),
                Err(message) => {
                    boms.set(Vec::new());
                    error.set(Some(message));
                }
            }
        });
    });

    let mut reload = move || revision.set(revision() + 1);

    let mut load_items = move |id: String| {
        selected.set(Some(id.clone()));
        spawn(async move {
            match ApiClient::new().bom_items(&id).await {
                Ok(rows) => items.set(rows),
                Err(message) => error.set(Some(message)),
            }
        });
    };

    let mut toggle_active = move |bom: BomDto| {
        busy.set(true);
        error.set(None);
        spawn(async move {
            let request = UpdateBomRequest {
                version: bom.version,
                is_default: bom.is_default,
                is_enabled: !bom.is_enabled,
                effective_from: bom.effective_from,
                effective_to: bom.effective_to,
                remark: bom.remark,
            };
            match ApiClient::new().update_bom(&bom.id, request).await {
                Ok(_) => on_notice.call("BOM 启停已更新".into()),
                Err(message) => error.set(Some(message)),
            }
            busy.set(false);
            revision.set(revision() + 1);
        });
    };

    rsx! {
        div { class: "panel boms",
            div { class: "panel-header",
                div {
                    h3 { "BOM / 配方" }
                    span { class: "muted", "父子件均引用物料 goods；版本、默认版本与生效期校验" }
                }
                button { class: "ghost", disabled: busy(), onclick: move |_| reload(), "刷新" }
            }
            div { class: "form-grid",
                label { "父件 goods ID 筛选" input { value: "{goods_filter}", oninput: move |e| goods_filter.set(e.value()) } }
            }
            if let Some(message) = error() {
                div { class: "alert error", "{message}" }
            }
            if admin {
                form {
                    class: "form-grid",
                    onsubmit: move |event| {
                        event.prevent_default();
                        if goods_id().trim().is_empty() || effective_from().trim().is_empty() {
                            error.set(Some("父件 goods ID 与生效日期必须填写".into()));
                            return;
                        }
                        let request = CreateBomRequest {
                            goods_id: goods_id(),
                            version: version(),
                            is_default: is_default(),
                            effective_from: effective_from(),
                            effective_to: None,
                            remark: None,
                        };
                        busy.set(true);
                        error.set(None);
                        spawn(async move {
                            match ApiClient::new().create_bom(request).await {
                                Ok(_) => { on_notice.call("BOM 已创建".into()); revision.set(revision() + 1); }
                                Err(message) => error.set(Some(message)),
                            }
                            busy.set(false);
                        });
                    },
                    label { "父件 goods ID" input { value: "{goods_id}", oninput: move |e| goods_id.set(e.value()) } }
                    label { "版本" input { value: "{version}", oninput: move |e| version.set(e.value()) } }
                    label { "设为默认"
                        input { r#type: "checkbox", checked: is_default(), oninput: move |e| is_default.set(e.value().parse().unwrap_or(false)) }
                    }
                    label { "生效日期" input { r#type: "date", value: "{effective_from}", oninput: move |e| effective_from.set(e.value()) } }
                    div { class: "form-actions", button { class: "primary", disabled: busy(), "创建 BOM" } }
                }
            }
            div { class: "table-wrap", table {
                thead { tr {
                    th { "父件 goods" } th { "版本" } th { "默认" } th { "启用" }
                    th { "状态" } th { "生效期" } th { "操作" }
                } }
                tbody {
                    for bom in boms() {
                        tr { key: "{bom.id}",
                            td { "{bom.goods_id}" }
                            td { "{bom.version}" }
                            td { if bom.is_default { "是" } else { "否" } }
                            td { if bom.is_enabled { "是" } else { "否" } }
                            td { "{bom.status}" }
                            td {
                                span { "{bom.effective_from}" }
                                if let Some(ref to) = bom.effective_to { span { " → {to}" } }
                            }
                            td {
                                button { class: "ghost", onclick: {
                                    let id = bom.id.clone();
                                    move |_| load_items(id.clone())
                                }, "明细" }
                                if admin {
                                    button { class: "ghost", disabled: busy(), onclick: {
                                        let row = bom.clone();
                                        move |_| toggle_active(row.clone())
                                    }, "启停" }
                                    button { class: "ghost", disabled: busy(), onclick: {
                                        let id = bom.id.clone();
                                        move |_| {
                                            let id = id.clone();
                                            busy.set(true);
                                            spawn(async move {
                                                match ApiClient::new().delete_bom(&id).await {
                                                    Ok(_) => { on_notice.call("BOM 已删除".into()); revision.set(revision() + 1); }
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
                    h4 { "BOM 明细" }
                    div { class: "table-wrap", table {
                        thead { tr { th { "子件 goods" } th { "用量" } th { "操作" } } }
                        tbody {
                            for item in items() {
                                tr { key: "{item.id}",
                                    td { "{item.material_goods_id}" }
                                    td { "{item.quantity}" }
                                    td {
                                        if admin {
                                            button { class: "ghost", disabled: busy(), onclick: {
                                                let bom_id = id.clone();
                                                let item_id = item.id.clone();
                                                move |_| {
                                                    let bom_id = bom_id.clone();
                                                    let item_id = item_id.clone();
                                                    busy.set(true);
                                                    spawn(async move {
                                                        match ApiClient::new().delete_bom_item(&bom_id, &item_id).await {
                                                            Ok(_) => { on_notice.call("子件已删除".into()); load_items(bom_id); }
                                                            Err(message) => error.set(Some(message)),
                                                        }
                                                        busy.set(false);
                                                    });
                                                }
                                            }, "删除子件" }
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
                                let Ok(qty) = Decimal::from_str(&quantity()) else {
                                    error.set(Some("用量必须为十进制数".into()));
                                    return;
                                };
                                let bom_id = id.clone();
                                busy.set(true);
                                spawn(async move {
                                    match ApiClient::new().add_bom_item(&bom_id, AddBomItemRequest {
                                        material_goods_id: material_id(),
                                        quantity: qty,
                                    }).await {
                                        Ok(_) => { on_notice.call("明细已添加".into()); load_items(bom_id); }
                                        Err(message) => error.set(Some(message)),
                                    }
                                    busy.set(false);
                                });
                            },
                            label { "子件 goods ID" input { value: "{material_id}", oninput: move |e| material_id.set(e.value()) } }
                            label { "用量" input { value: "{quantity}", oninput: move |e| quantity.set(e.value()) } }
                            div { class: "form-actions", button { class: "primary", disabled: busy(), "添加子件" } }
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
    fn bom_quantity_decimal_parsing() {
        assert!(Decimal::from_str("2.5").is_ok());
        assert!(Decimal::from_str("bad").is_err());
    }
}
