use std::collections::HashSet;

use chrono::NaiveDate;
use dioxus::html::FileData;
use dioxus::prelude::*;
use jxc_contracts::*;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::api::ApiClient;

pub(super) fn category_kind(kind: crate::layout::MasterKind) -> &'static str {
    match kind {
        crate::layout::MasterKind::Products => "product",
        crate::layout::MasterKind::Warehouses => "warehouse",
        crate::layout::MasterKind::Partners => "partner",
    }
}

pub(super) fn category_name(categories: &[CategoryDto], id: Option<Uuid>) -> String {
    id.and_then(|id| categories.iter().find(|item| item.id == id))
        .map(|item| item.name.clone())
        .unwrap_or_else(|| "未分类".into())
}

pub(super) fn flatten_categories(categories: &[CategoryDto]) -> Vec<(CategoryDto, usize)> {
    fn visit(
        categories: &[CategoryDto],
        parent: Option<Uuid>,
        depth: usize,
        output: &mut Vec<(CategoryDto, usize)>,
    ) {
        for item in category_children(categories, parent) {
            output.push((item.clone(), depth));
            visit(categories, Some(item.id), depth + 1, output);
        }
    }
    let mut output = Vec::new();
    visit(categories, None, 0, &mut output);
    output
}

pub(super) fn category_children(
    categories: &[CategoryDto],
    parent: Option<Uuid>,
) -> Vec<CategoryDto> {
    let mut children: Vec<_> = categories
        .iter()
        .filter(|item| item.parent_id == parent)
        .cloned()
        .collect();
    children.sort_by(|left, right| {
        left.sort_order
            .cmp(&right.sort_order)
            .then_with(|| left.code.cmp(&right.code))
            .then_with(|| left.id.cmp(&right.id))
    });
    children
}

pub(super) fn visible_categories(
    categories: &[CategoryDto],
    expanded: &HashSet<Uuid>,
) -> Vec<(CategoryDto, usize)> {
    fn visit(
        categories: &[CategoryDto],
        parent: Option<Uuid>,
        depth: usize,
        expanded: &HashSet<Uuid>,
        output: &mut Vec<(CategoryDto, usize)>,
    ) {
        for item in category_children(categories, parent) {
            output.push((item.clone(), depth));
            if expanded.contains(&item.id) {
                visit(categories, Some(item.id), depth + 1, expanded, output);
            }
        }
    }
    let mut output = Vec::new();
    visit(categories, None, 0, expanded, &mut output);
    output
}

pub(super) fn adjacent_category(
    categories: &[CategoryDto],
    category: &CategoryDto,
    move_up: bool,
) -> Option<CategoryDto> {
    let siblings = category_children(categories, category.parent_id);
    let index = siblings.iter().position(|item| item.id == category.id)?;
    let target = if move_up {
        index.checked_sub(1)?
    } else {
        index + 1
    };
    siblings.get(target).cloned()
}

#[component]
pub(super) fn CategoryEditor(
    kind: &'static str,
    categories: Vec<CategoryDto>,
    value: Option<CategoryDto>,
    default_parent: Option<Uuid>,
    on_close: EventHandler<()>,
    on_saved: EventHandler<String>,
) -> Element {
    let existing = value.clone();
    let mut parent_id = use_signal(|| {
        existing
            .as_ref()
            .and_then(|item| item.parent_id)
            .or(default_parent)
            .map(|id| id.to_string())
            .unwrap_or_default()
    });
    let mut code = use_signal(|| {
        existing
            .as_ref()
            .map(|item| item.code.clone())
            .unwrap_or_default()
    });
    let mut name = use_signal(|| {
        existing
            .as_ref()
            .map(|item| item.name.clone())
            .unwrap_or_default()
    });
    let mut sort_order = use_signal(|| {
        existing
            .as_ref()
            .map(|item| item.sort_order.to_string())
            .unwrap_or_else(|| "0".into())
    });
    let mut active = use_signal(|| existing.as_ref().map(|item| item.active).unwrap_or(true));
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let existing_id = existing.as_ref().map(|item| item.id);
    let parent_options: Vec<_> = flatten_categories(&categories)
        .into_iter()
        .filter(|(item, _)| {
            item.active
                && existing_id
                    .is_none_or(|current| !category_in_subtree(&categories, item.id, current))
        })
        .collect();

    rsx! {
        form {
            class: "panel category-editor",
            onsubmit: move |event| {
                event.prevent_default();
                if name().trim().is_empty() || code().trim().is_empty() {
                    error.set(Some("分类编码和名称不能为空".into()));
                    return;
                }
                let parent_id = optional_uuid(&parent_id());
                let sort_order = match sort_order().trim().parse::<i32>() {
                    Ok(value) => value,
                    Err(_) => { error.set(Some("排序值必须是整数".into())); return; }
                };
                busy.set(true);
                let id = existing_id;
                spawn(async move {
                    let result = if let Some(id) = id {
                        ApiClient::new().update_category(kind, id, UpdateCategoryRequest {
                            parent_id, name: name().trim().into(), sort_order, active: active(),
                        }).await
                    } else {
                        ApiClient::new().create_category(kind, CreateCategoryRequest {
                            kind: kind.into(), parent_id, code: code().trim().into(),
                            name: name().trim().into(), sort_order,
                        }).await
                    };
                    match result {
                        Ok(_) => on_saved.call(if id.is_some() { "分类已更新".into() } else { "分类已创建".into() }),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            div { class: "panel-header",
                h3 { if existing.is_some() { "编辑分类" } else { "新增分类" } }
                button { r#type: "button", class: "close-btn", onclick: move |_| on_close.call(()), "关闭" }
            }
            div { class: "form-grid",
                label { "父分类"
                    select { value: "{parent_id}", onchange: move |event| parent_id.set(event.value()),
                        option { value: "", "顶级分类" }
                        for (item, depth) in parent_options {
                            option {
                                key: "{item.id}",
                                value: "{item.id}",
                                selected: parent_id() == item.id.to_string(),
                                {format!("{}　{}", depth, item.name)}
                            }
                        }
                    }
                }
                label { "编码" input { value: "{code}", disabled: existing.is_some(), oninput: move |event| code.set(event.value()) } }
                label { "名称" input { value: "{name}", oninput: move |event| name.set(event.value()) } }
                label { "排序" input { value: "{sort_order}", oninput: move |event| sort_order.set(event.value()) } }
                label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用" }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions", button { class: "primary", disabled: busy(), "保存分类" } }
        }
    }
}

fn category_in_subtree(categories: &[CategoryDto], id: Uuid, ancestor: Uuid) -> bool {
    let mut current = Some(id);
    while let Some(id) = current {
        if id == ancestor {
            return true;
        }
        current = categories
            .iter()
            .find(|item| item.id == id)
            .and_then(|item| item.parent_id);
    }
    false
}

pub(super) fn optional_uuid(value: &str) -> Option<Uuid> {
    (!value.trim().is_empty())
        .then(|| value.trim().parse().ok())
        .flatten()
}

pub(super) fn optional(value: String) -> Option<String> {
    let value = value.trim().to_string();
    (!value.is_empty()).then_some(value)
}

/// 格式化可选价格：去掉数据库 NUMERIC 带的多余小数零（12.5000 → 12.5），未填显示「—」。
pub(super) fn format_price(value: Option<Decimal>) -> String {
    value
        .map(|price| price.normalize().to_string())
        .unwrap_or_else(|| "—".into())
}

/// 解析可选价格：空串视为未填，非数字给出错误提示。
pub(super) fn parse_price_field(label: &str, value: &str) -> Result<Option<Decimal>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    value
        .parse::<Decimal>()
        .map(Some)
        .map_err(|_| format!("{label}格式不正确，请输入数字"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn category(code: &str, parent_id: Option<Uuid>, sort_order: i32) -> CategoryDto {
        let now = chrono::Utc::now();
        CategoryDto {
            id: Uuid::new_v4(),
            kind: "product".into(),
            parent_id,
            code: code.into(),
            name: code.into(),
            sort_order,
            active: true,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn visible_categories_only_includes_descendants_of_expanded_nodes() {
        let root = category("ROOT", None, 0);
        let child = category("CHILD", Some(root.id), 0);
        let grandchild = category("GRANDCHILD", Some(child.id), 0);
        let other = category("OTHER", None, 10);
        let categories = vec![
            grandchild.clone(),
            other.clone(),
            child.clone(),
            root.clone(),
        ];

        let collapsed = visible_categories(&categories, &HashSet::new());
        assert_eq!(
            collapsed
                .iter()
                .map(|(item, depth)| (item.id, *depth))
                .collect::<Vec<_>>(),
            vec![(root.id, 0), (other.id, 0)]
        );

        let expanded = visible_categories(&categories, &HashSet::from([root.id]));
        assert_eq!(
            expanded
                .iter()
                .map(|(item, depth)| (item.id, *depth))
                .collect::<Vec<_>>(),
            vec![(root.id, 0), (child.id, 1), (other.id, 0)]
        );
    }

    #[test]
    fn adjacent_category_uses_sibling_order_and_returns_none_at_boundaries() {
        let first = category("A", None, 0);
        let second = category("B", None, 0);
        let third = category("C", None, 10);
        let child = category("CHILD", Some(first.id), 0);
        let categories = vec![third.clone(), child, second.clone(), first.clone()];

        assert!(adjacent_category(&categories, &first, true).is_none());
        assert_eq!(
            adjacent_category(&categories, &first, false).unwrap().id,
            second.id
        );
        assert_eq!(
            adjacent_category(&categories, &second, true).unwrap().id,
            first.id
        );
        assert_eq!(
            adjacent_category(&categories, &second, false).unwrap().id,
            third.id
        );
        assert!(adjacent_category(&categories, &third, false).is_none());
    }

    fn product(image: Option<String>, purchase: Option<Decimal>) -> ProductDto {
        let now = chrono::Utc::now();
        ProductDto {
            id: Uuid::now_v7(),
            sku: "OLD-1".into(),
            name: "旧商品".into(),
            display_name: "旧商品".into(),
            display_alias_id: None,
            display_alias_sort_order: None,
            specification: None,
            image_url: image,
            unit: "件".into(),
            base_unit_id: Uuid::now_v7(),
            category_id: None,
            attributes: ProductAttributes {
                reference_purchase_price: purchase,
                ..ProductAttributes::default()
            },
            active: true,
            created_at: now,
            updated_at: now,
        }
    }

    fn goods(image: Option<String>, purchase: Option<Decimal>) -> GoodsDto {
        GoodsDto {
            id: Uuid::now_v7(),
            goods_code: "G-1".into(),
            name: "共享物料".into(),
            spec_base: None,
            image_url: image,
            base_unit_id: None,
            base_unit_name: "件".into(),
            category_id: None,
            reference_purchase_price: purchase,
            reference_sale_price: None,
            flags: GoodsFlagsDto::default(),
            active: true,
            merged_to_goods_id: None,
        }
    }

    #[test]
    fn product_summary_prefers_bound_goods_without_fallback_after_clear() {
        let old = product(Some("old-image".into()), Some(Decimal::new(99, 2)));
        let shared = goods(None, None);
        let summary = product_shared_summary(&old, Some(&shared));
        assert_eq!(summary.0, None, "物料清空图片后不得回退旧商品图");
        assert_eq!(summary.2, None, "物料清空参考价后不得回退旧价格");
    }

    #[test]
    fn product_summary_uses_legacy_values_without_binding() {
        let old = product(Some("old-image".into()), Some(Decimal::new(99, 2)));
        let summary = product_shared_summary(&old, None);
        assert_eq!(summary.0.as_deref(), Some("old-image"));
        assert_eq!(summary.2, Some(Decimal::new(99, 2)));
    }
}

#[component]
pub(super) fn ConfirmDialog(
    title: String,
    message: String,
    confirm_label: String,
    busy: bool,
    #[props(default)] confirm_disabled: bool,
    #[props(default)] details: Option<Element>,
    error: Option<String>,
    on_cancel: EventHandler<()>,
    on_confirm: EventHandler<()>,
) -> Element {
    rsx! {
        div {
            class: "modal-backdrop",
            role: "alertdialog",
            aria_modal: "true",
            aria_label: "{title}",
            onclick: move |event| event.stop_propagation(),
            section { class: "panel confirm-dialog",
                h3 { "{title}" }
                p { "{message}" }
                if let Some(details) = details { {details} }
                if let Some(message) = error { div { class: "alert error", "{message}" } }
                div { class: "form-actions",
                    button { class: "ghost", disabled: busy, onclick: move |_| on_cancel.call(()), "取消" }
                    button {
                        class: "danger",
                        disabled: busy || confirm_disabled,
                        onclick: move |_| on_confirm.call(()),
                        if busy { "处理中…" } else { "{confirm_label}" }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn NamingPanel(
    owner: &'static str,
    id: Uuid,
    alias_type: &'static str,
    display_name: String,
    display_sort_order: Option<i32>,
    revision: Signal<u64>,
    admin: bool,
    #[props(default)] aggregate_goods_id: Option<Uuid>,
    #[props(default)] current_product_id: Option<Uuid>,
    on_alias_changed: EventHandler<()>,
) -> Element {
    let is_name_alias = alias_type == "name";
    let panel_title = if is_name_alias {
        "有序别名与对外名称"
    } else {
        "编码别名"
    };
    let panel_help = if is_name_alias {
        "顺序号从 1 开始；历史名称只读。展示和打印统一使用所选别名，未选择时使用主名称。"
    } else {
        "同一往来单位可以维护多个编码别名，顺序号独立编号；商品搜索可匹配这些编码。"
    };
    let mut aliases = use_signal(Vec::<AliasDto>::new);
    let mut alias_name = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut refresh = use_signal(|| 0_u64);
    let mut deleting_alias = use_signal(|| None::<AliasDto>);
    let mut delete_busy = use_signal(|| false);
    let mut delete_error = use_signal(|| None::<String>);
    // 全局时区偏移（小时），从 App context 读取
    let tz_offset = use_context::<Signal<i64>>();

    use_effect(move || {
        let _ = revision();
        let _ = refresh();
        spawn(async move {
            match ApiClient::new()
                .aliases_for_goods(owner, id, aggregate_goods_id)
                .await
            {
                Ok(page) => aliases.set(page.items),
                Err(message) => error.set(Some(message)),
            }
        });
    });

    let confirm_delete = move |_| {
        let Some(alias) = deleting_alias() else {
            return;
        };
        if delete_busy() {
            return;
        }
        delete_busy.set(true);
        delete_error.set(None);
        spawn(async move {
            match ApiClient::new().delete_alias(owner, id, alias.id).await {
                Ok(()) => {
                    deleting_alias.set(None);
                    refresh.set(refresh() + 1);
                    revision.set(revision() + 1);
                }
                Err(message) => delete_error.set(Some(message)),
            }
            delete_busy.set(false);
        });
    };

    rsx! {
        section { class: "panel",
            h3 { "{panel_title}" }
            p { class: "muted", "{panel_help}" }
            if is_name_alias {
                div { class: "detail-item",
                    small { "当前对外展示 / 打印名称" }
                    strong { "{display_name}" }
                }
            }
            if admin {
                div { class: "alias-admin-row",
                if is_name_alias {
                    label { class: "check-line alias-sort-pick",
                    "选择别名顺序号"
                    select {
                        onchange: move |event| {
                            let sort_order = event.value().parse::<i32>().ok();
                            spawn(async move {
                                match ApiClient::new().set_display_alias(owner, id, DisplayAliasRequest { sort_order }).await {
                                    Ok(_) => { revision.set(revision() + 1); on_alias_changed.call(()); }
                                    Err(message) => error.set(Some(message)),
                                }
                            });
                        },
                        option { value: "", selected: display_sort_order.is_none(), "使用主名称" }
                        for alias in aliases().into_iter().filter(|alias| alias.active && alias.alias_type == alias_type && current_product_id.map(|id| alias.owner_id == id).unwrap_or(true)) {
                            option {
                                key: "{alias.id}",
                                value: "{alias.sort_order}",
                                selected: display_sort_order == Some(alias.sort_order),
                                "{alias.sort_order} · {alias.name}"
                            }
                        }
                    }
                    }
                }
                form {
                    class: "toolbar alias-toolbar",
                    onsubmit: move |event| {
                        event.prevent_default();
                        if alias_name().trim().is_empty() { error.set(Some("别名不能为空".into())); return; }
                        spawn(async move {
                            match ApiClient::new().create_alias(owner, id, CreateAliasRequest { name: alias_name().trim().into(), alias_type: Some(alias_type.into()) }).await {
                                Ok(_) => { alias_name.set(String::new()); refresh.set(refresh() + 1); },
                                Err(message) => error.set(Some(message)),
                            }
                        });
                    },
                    input { placeholder: if is_name_alias { "新增别名" } else { "新增编码别名" }, value: "{alias_name}", oninput: move |event| alias_name.set(event.value()) }
                    button { class: "primary", if is_name_alias { "添加别名" } else { "添加编码别名" } }
                }
                }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "table-wrap", table {
                thead { tr { th { "顺序号" } th { if is_name_alias { "别名" } else { "编码别名" } } th { "来源" } th { "变更时间" } th { "状态" } th { "操作" } } }
                tbody {
                    for alias in aliases().into_iter().filter(|alias| alias.alias_type == alias_type) {
                        tr { key: "{alias.id}",
                            td { "{alias.sort_order}" }
                            td { strong { "{alias.name}" } }
                            td { if alias.source == "rename" { "历史名称（只读）" } else { "手工别名" } }
                            td {
                                {if alias.source == "rename" {
                                    alias.historical_changed_at.map(|value| {
                                        let local = value + chrono::Duration::hours(tz_offset());
                                        local.format("%Y-%m-%d %H:%M").to_string()
                                    }).unwrap_or_else(|| "—".into())
                                } else {
                                    let local = alias.created_at + chrono::Duration::hours(tz_offset());
                                    local.format("%Y-%m-%d %H:%M").to_string()
                                }}
                            }
                            td { span { class: if alias.active { "tag green" } else { "tag" }, if alias.active { "启用" } else { "停用" } } }
                            td {
                                if admin && current_product_id.is_some() && current_product_id != Some(alias.owner_id) {
                                    span { class: "muted", "其他旧商品记录，请到对应商品维护" }
                                } else if admin {
                                    div { class: "alias-op",
                                        if alias.source != "rename" {
                                            input {
                                                class: "sort-order-input",
                                                r#type: "number",
                                                min: "1",
                                                value: "{alias.sort_order}",
                                                onchange: {
                                                    let alias = alias.clone();
                                                    move |event| {
                                                        let Ok(sort_order) = event.value().parse::<i32>() else {
                                                            error.set(Some("顺序号必须是整数".into()));
                                                            return;
                                                        };
                                                        let alias = alias.clone();
                                                        spawn(async move {
                                                            match ApiClient::new().update_alias(owner, id, alias.id, UpdateAliasRequest {
                                                                name: alias.name, active: alias.active, sort_order,
                                                            }).await {
                                                                Ok(_) => { refresh.set(refresh() + 1); revision.set(revision() + 1); },
                                                                Err(message) => error.set(Some(message)),
                                                            }
                                                        });
                                                    }
                                                },
                                            }
                                            button { class: "ghost", onclick: {
                                                let alias = alias.clone();
                                                move |_| {
                                                    let alias = alias.clone();
                                                    spawn(async move {
                                                        match ApiClient::new().update_alias(owner, id, alias.id, UpdateAliasRequest {
                                                            name: alias.name, active: !alias.active, sort_order: alias.sort_order,
                                                        }).await {
                                                            Ok(_) => { refresh.set(refresh() + 1); revision.set(revision() + 1); },
                                                            Err(message) => error.set(Some(message)),
                                                        }
                                                    });
                                                }
                                            }, if alias.active { "停用" } else { "启用" } }
                                        }
                                        button { class: "danger", onclick: {
                                            let alias = alias.clone();
                                            move |_| {
                                                delete_error.set(None);
                                                deleting_alias.set(Some(alias.clone()));
                                            }
                                        }, "删除" }
                                    }
                                }
                            }
                        }
                    }
                }
            } }
            if !aliases().iter().any(|alias| alias.alias_type == alias_type) { p { class: "muted", "暂无别名" } }
        }
        if let Some(alias) = deleting_alias() {
            ConfirmDialog {
                title: format!("删除别名“{}”？", alias.name),
                message: "删除后无法恢复，确认继续吗？".to_string(),
                confirm_label: "确认删除".to_string(),
                busy: delete_busy(),
                error: delete_error(),
                on_cancel: move |_| deleting_alias.set(None),
                on_confirm: confirm_delete,
            }
        }
    }
}

#[component]
pub(super) fn ProductBarcodesPanel(
    product_id: Uuid,
    revision: Signal<u64>,
    admin: bool,
    #[props(default)] sku_id: Option<Uuid>,
) -> Element {
    let mut barcodes = use_signal(Vec::<ProductBarcodeDto>::new);
    let mut loading = use_signal(|| true);
    let mut code_type = use_signal(|| "ean13".to_string());
    let mut code_value = use_signal(String::new);
    let mut is_primary = use_signal(|| false);
    let mut valid_from = use_signal(String::new);
    let mut valid_to = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut refresh = use_signal(|| 0_u64);
    let mut deleting = use_signal(|| None::<ProductBarcodeDto>);
    let mut delete_busy = use_signal(|| false);
    let mut delete_error = use_signal(|| None::<String>);

    use_effect(move || {
        let _ = revision();
        let _ = refresh();
        loading.set(true);
        spawn(async move {
            match ApiClient::new().product_barcodes(product_id).await {
                Ok(items) => barcodes.set(
                    items
                        .into_iter()
                        .filter(|item| {
                            sku_id
                                .map(|id| item.sku_id == Some(id) || item.sku_id.is_none())
                                .unwrap_or(true)
                        })
                        .collect(),
                ),
                Err(message) => error.set(Some(message)),
            }
            loading.set(false);
        });
    });

    rsx! {
        section { class: "panel",
            div { class: "panel-header",
                h3 { "商品条码" }
                if admin {
                    span { class: "muted", "支持 EAN-13、EAN-8、UPC-A、称码、供应商编码与箱码" }
                }
            }
            if admin {
                div { class: "barcode-admin-row",
                    select {
                        value: "{code_type}",
                        onchange: move |event| code_type.set(event.value()),
                        option { value: "ean13", selected: code_type() == "ean13", "EAN-13" }
                        option { value: "ean8", selected: code_type() == "ean8", "EAN-8" }
                        option { value: "upc_a", selected: code_type() == "upc_a", "UPC-A" }
                        option { value: "scale_plu", selected: code_type() == "scale_plu", "电子秤称码" }
                        option { value: "supplier", selected: code_type() == "supplier", "供应商编码" }
                        option { value: "case", selected: code_type() == "case", "箱码" }
                    }
                    input {
                        value: "{code_value}",
                        placeholder: barcode_placeholder(&code_type()),
                        oninput: move |event| code_value.set(event.value()),
                    }
                    label { class: "check-line",
                        input {
                            r#type: "checkbox",
                            checked: is_primary(),
                            onchange: move |event| is_primary.set(event.checked()),
                        }
                        "设为主码"
                    }
                    label { class: "check-line", "生效"
                        input {
                            r#type: "date",
                            value: "{valid_from}",
                            oninput: move |event| valid_from.set(event.value()),
                        }
                    }
                    label { class: "check-line", "失效"
                        input {
                            r#type: "date",
                            value: "{valid_to}",
                            oninput: move |event| valid_to.set(event.value()),
                        }
                    }
                    button {
                        class: "primary",
                        disabled: busy(),
                        onclick: move |_| {
                            if code_value().trim().is_empty() {
                                error.set(Some("条码不能为空".into()));
                                return;
                            }
                            if busy() { return; }
                            let from = match parse_optional_date("生效日期", &valid_from()) {
                                Ok(value) => value,
                                Err(message) => {
                                    error.set(Some(message));
                                    return;
                                }
                            };
                            let to = match parse_optional_date("失效日期", &valid_to()) {
                                Ok(value) => value,
                                Err(message) => {
                                    error.set(Some(message));
                                    return;
                                }
                            };
                            busy.set(true);
                            error.set(None);
                            spawn(async move {
                                let request = CreateProductBarcodeRequest {
                                    code_type: code_type(),
                                    code_value: code_value(),
                                    sku_id,
                                    is_primary: is_primary(),
                                    valid_from: from,
                                    valid_to: to,
                                };
                                match ApiClient::new().create_product_barcode(product_id, request).await {
                                    Ok(_) => {
                                        code_value.set(String::new());
                                        is_primary.set(false);
                                        valid_from.set(String::new());
                                        valid_to.set(String::new());
                                        refresh.set(refresh() + 1);
                                    }
                                    Err(message) => error.set(Some(message)),
                                }
                                busy.set(false);
                            });
                        },
                        "添加条码"
                    }
                }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "table-wrap", table {
                thead { tr { th { "类型" } th { "条码" } th { "有效期" } th { "主码" } th { "状态" } th { "操作" } } }
                tbody {
                    if loading() {
                        tr { td { colspan: "6", class: "muted", "正在加载条码…" } }
                    } else if barcodes().is_empty() {
                        tr { td { colspan: "6", class: "muted", "暂无条码" } }
                    } else {
                        for barcode in barcodes() {
                            tr { key: "{barcode.id}",
                                td { {barcode_type_label(&barcode.code_type)} }
                                td { strong { "{barcode.code_value}" } }
                                td { {barcode_validity_label(barcode.valid_from, barcode.valid_to)} }
                                td { if barcode.is_primary { span { class: "tag green", "主码" } } else { "—" } }
                                td { span { class: if barcode.active { "tag green" } else { "tag" }, if barcode.active { "启用" } else { "停用" } } }
                                td { if admin { div { class: "actions",
                                    if barcode.active && !barcode.is_primary {
                                        button {
                                            class: "ghost",
                                            disabled: busy(),
                                            onclick: {
                                                let barcode = barcode.clone();
                                                move |_| update_barcode_state(product_id, barcode.clone(), true, true, busy, error, refresh)
                                            },
                                            "设为主码"
                                        }
                                    }
                                    button {
                                        class: "ghost",
                                        disabled: busy(),
                                        onclick: {
                                            let barcode = barcode.clone();
                                            move |_| {
                                                let active = !barcode.active;
                                                let primary = if active { barcode.is_primary } else { false };
                                                update_barcode_state(product_id, barcode.clone(), active, primary, busy, error, refresh)
                                            }
                                        },
                                        if barcode.active { "停用" } else { "启用" }
                                    }
                                    button {
                                        class: "danger",
                                        onclick: {
                                            let barcode = barcode.clone();
                                            move |_| { delete_error.set(None); deleting.set(Some(barcode.clone())); }
                                        },
                                        "删除"
                                    }
                                } } }
                            }
                        }
                    }
                }
            } }
            p { class: "muted", "GTIN 类型会校验长度与校验位；称码允许 1-8 位数字并保留前导零；供应商编码/箱码统一大写。租户内条码值唯一，扫码时会按生效日期过滤。" }
        }
        if let Some(barcode) = deleting() {
            ConfirmDialog {
                title: "删除商品条码".to_string(),
                message: format!("将删除条码 {}，删除后不可恢复。确认继续吗？", barcode.code_value),
                confirm_label: "确认删除".to_string(),
                busy: delete_busy(),
                error: delete_error(),
                on_cancel: move |_| { deleting.set(None); delete_error.set(None); },
                on_confirm: {
                    let barcode_id = barcode.id;
                    move |_| {
                        delete_busy.set(true);
                        delete_error.set(None);
                        spawn(async move {
                            match ApiClient::new().delete_product_barcode(product_id, barcode_id).await {
                                Ok(()) => {
                                    delete_busy.set(false);
                                    deleting.set(None);
                                    refresh.set(refresh() + 1);
                                }
                                Err(message) => {
                                    delete_busy.set(false);
                                    delete_error.set(Some(message));
                                }
                            }
                        });
                    }
                },
            }
        }
    }
}

fn update_barcode_state(
    product_id: Uuid,
    barcode: ProductBarcodeDto,
    active: bool,
    is_primary: bool,
    mut busy: Signal<bool>,
    mut error: Signal<Option<String>>,
    mut refresh: Signal<u64>,
) {
    if busy() {
        return;
    }
    busy.set(true);
    error.set(None);
    spawn(async move {
        let request = UpdateProductBarcodeRequest {
            code_type: barcode.code_type.clone(),
            code_value: barcode.code_value.clone(),
            active,
            is_primary,
            valid_from: barcode.valid_from,
            valid_to: barcode.valid_to,
        };
        match ApiClient::new()
            .update_product_barcode(product_id, barcode.id, request)
            .await
        {
            Ok(_) => refresh.set(refresh() + 1),
            Err(message) => error.set(Some(message)),
        }
        busy.set(false);
    });
}

fn barcode_type_label(value: &str) -> &'static str {
    match value {
        "ean13" => "EAN-13",
        "ean8" => "EAN-8",
        "upc_a" => "UPC-A",
        "scale_plu" => "电子秤称码",
        "supplier" => "供应商编码",
        "case" => "箱码",
        _ => "条码",
    }
}

fn barcode_placeholder(code_type: &str) -> &'static str {
    match code_type {
        "ean13" => "13 位 EAN-13 条码",
        "ean8" => "8 位 EAN-8 条码",
        "upc_a" => "12 位 UPC-A 条码",
        "scale_plu" => "1-8 位称码",
        "supplier" => "供应商编码",
        "case" => "箱码",
        _ => "条码",
    }
}

fn barcode_validity_label(valid_from: Option<NaiveDate>, valid_to: Option<NaiveDate>) -> String {
    match (valid_from, valid_to) {
        (None, None) => "长期".into(),
        (Some(from), None) => format!("{from} 起"),
        (None, Some(to)) => format!("至 {to}"),
        (Some(from), Some(to)) => format!("{from} ~ {to}"),
    }
}

fn parse_optional_date(label: &str, value: &str) -> Result<Option<NaiveDate>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map(Some)
        .map_err(|_| format!("{label}格式不正确，应为 YYYY-MM-DD"))
}

type ProductSharedSummary = (
    Option<String>,
    Option<Uuid>,
    Option<Decimal>,
    Option<Decimal>,
);

fn product_shared_summary(product: &ProductDto, goods: Option<&GoodsDto>) -> ProductSharedSummary {
    if let Some(goods) = goods {
        (
            goods.image_url.clone(),
            goods.category_id,
            goods.reference_purchase_price,
            goods.reference_sale_price,
        )
    } else {
        (
            product.image_url.clone(),
            product.category_id,
            product.attributes.reference_purchase_price,
            product.attributes.reference_sale_price,
        )
    }
}

#[component]
pub(super) fn ProductDetail(
    initial_product: ProductDto,
    categories: Vec<CategoryDto>,
    user: CurrentUser,
    on_saved: EventHandler<String>,
    on_clear_notice: EventHandler<()>,
    on_alias_changed: EventHandler<()>,
) -> Element {
    let id = initial_product.id;
    let mut product = use_signal(|| Some(initial_product));
    let mut units = use_signal(Vec::<ProductUnitDto>::new);
    let mut links = use_signal(Vec::<ProductPartnerLinkDto>::new);
    let mut partners = use_signal(Vec::<PartnerDto>::new);
    let mut units_loading = use_signal(|| true);
    let mut partners_loading = use_signal(|| true);
    let mut links_loading = use_signal(|| true);
    let mut relation_tab = use_signal(|| "supplier".to_string());
    let mut revision = use_signal(|| 0_u64);
    let mut error = use_signal(|| None::<String>);
    let mut show_unit = use_signal(|| None::<Option<ProductUnitDto>>);
    let mut show_link = use_signal(|| None::<Option<ProductPartnerLinkDto>>);
    let mut confirm_delete_link = use_signal(|| None::<ProductPartnerLinkDto>);
    let mut delete_link_busy = use_signal(|| false);
    let mut delete_link_error = use_signal(|| None::<String>);
    let mut preview_image = use_signal(|| None::<String>);
    let mut shared_goods = use_signal(|| None::<GoodsDto>);
    let mut bound_sku = use_signal(|| None::<SkuDto>);
    let mut binding_loaded = use_signal(|| false);
    let mut binding_error = use_signal(|| None::<String>);
    let mut binding_generation = use_signal(|| 0_u64);

    use_effect(move || {
        let _ = revision();
        let generation = binding_generation.peek().wrapping_add(1);
        binding_generation.set(generation);
        binding_loaded.set(false);
        binding_error.set(None);
        shared_goods.set(None);
        bound_sku.set(None);
        spawn(async move {
            let current = move || *binding_generation.peek() == generation;
            let api = ApiClient::new();
            let bindings = match api.product_sku_bindings().await {
                Ok(items) => items,
                Err(message) => {
                    if current() {
                        binding_error.set(Some(format!("无法核对 SKU 绑定：{message}")));
                        binding_loaded.set(true);
                    }
                    return;
                }
            };
            if !current() {
                return;
            }
            let Some(binding) = bindings.into_iter().find(|item| item.product_id == id) else {
                if current() {
                    shared_goods.set(None);
                    bound_sku.set(None);
                    binding_loaded.set(true);
                }
                return;
            };
            let sku = match api.sku_detail(binding.sku_id).await {
                Ok(value) => value,
                Err(message) => {
                    if current() {
                        binding_error.set(Some(format!("无法读取绑定 SKU：{message}")));
                        binding_loaded.set(true);
                    }
                    return;
                }
            };
            if !current() {
                return;
            }
            let goods = match api.goods_detail(sku.goods_id).await {
                Ok(value) => value,
                Err(message) => {
                    if current() {
                        bound_sku.set(Some(sku));
                        binding_error.set(Some(format!("无法读取共享物料：{message}")));
                        binding_loaded.set(true);
                    }
                    return;
                }
            };
            if !current() {
                return;
            }
            bound_sku.set(Some(sku));
            shared_goods.set(Some(goods));
            binding_loaded.set(true);
        });
    });

    use_effect(move || {
        let _ = revision();
        units_loading.set(true);
        partners_loading.set(true);
        links_loading.set(true);
        spawn(async move {
            let api = ApiClient::new();
            match api.product(id).await {
                Ok(value) => product.set(Some(value)),
                Err(message) => error.set(Some(message)),
            }
        });
        spawn(async move {
            let result = ApiClient::new().product_units(id).await;
            if let Ok(items) = result {
                units.set(items);
            }
            units_loading.set(false);
        });
        spawn(async move {
            let result = ApiClient::new().partners("").await;
            if let Ok(page) = result {
                partners.set(page.items);
            }
            partners_loading.set(false);
        });
        spawn(async move {
            let result = ApiClient::new().product_partner_links(id, None).await;
            if let Ok(page) = result {
                links.set(page.items);
            }
            links_loading.set(false);
        });
    });

    let summary = product().map(|item| {
        // 绑定尚未核对或读取失败时，不能把旧商品残留字段当成共享物料值展示。
        let shared_ready = binding_loaded() && binding_error().is_none();
        let (image_url, category_id, purchase_price, sale_price) = if shared_ready {
            product_shared_summary(&item, shared_goods().as_ref())
        } else {
            (None, None, None, None)
        };
        let name = if shared_ready {
            shared_goods()
                .as_ref()
                .map_or(item.name.clone(), |goods| goods.name.clone())
        } else {
            String::new()
        };
        let unit = if shared_ready {
            shared_goods()
                .as_ref()
                .map_or(item.unit.clone(), |goods| goods.base_unit_name.clone())
        } else {
            String::new()
        };
        let active = if shared_ready {
            shared_goods()
                .as_ref()
                .map_or(item.active, |goods| goods.active)
        } else {
            item.active
        };
        let display_name = if item.display_alias_id.is_some() {
            item.display_name.clone()
        } else {
            name.clone()
        };
        (
            item,
            image_url,
            category_id,
            purchase_price,
            sale_price,
            name,
            unit,
            active,
            display_name,
        )
    });
    let barcode_panel_key = format!("{id}:{}", bound_sku().map(|sku| sku.id).unwrap_or_default());
    let alias_panel_key = format!(
        "{id}:{}",
        shared_goods().map(|goods| goods.id).unwrap_or_default()
    );

    rsx! {
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        if let Some(message) = binding_error() { div { class: "alert error", "{message}" } }
        if !binding_loaded() { p { class: "muted", "正在核对 SKU 绑定与共享物料…" } }
        if let Some((item, image_url, category_id, purchase_price, sale_price, name, unit, active, display_name)) = summary {
            div { class: "table-wrap", table { class: "detail-table",
                thead { tr {
                    th { "图片" } th { "SKU" } th { "对外展示 / 打印名称" } th { "主名称" }
                    th { "分类" } th { "基准单位" } th { "参考进价" } th { "参考售价" } th { "状态" }
                } }
                tbody { tr {
                    td {
                        if let Some(url) = image_url {
                            img {
                                class: "product-thumb", src: "{url}", alt: "商品图片",
                                onclick: {
                                    let url = url.clone();
                                    move |event: Event<MouseData>| {
                                        event.stop_propagation();
                                        preview_image.set(Some(url.clone()));
                                    }
                                },
                            }
                        } else {
                            span { class: "product-thumb product-thumb-empty", "无图" }
                        }
                    }
                    td {
                        strong { "{bound_sku().map(|sku| sku.sku_code).unwrap_or_else(|| item.sku.clone())}" }
                        if bound_sku().is_some() {
                            div { class: "muted", "旧商品 {item.sku}" }
                        }
                    }
                    td { strong { "{display_name}" } }
                    td { if display_name != name { "{name}" } else { "—" } }
                    td { "{category_name(&categories, category_id)}" }
                    td { "{unit}" }
                    td { "{format_price(purchase_price)}" }
                    td { "{format_price(sale_price)}" }
                    td { span { class: if active { "tag green" } else { "tag red" }, if active { "启用" } else { "停用" } } }
                } }
            } }
        }
        if binding_loaded() && binding_error().is_none() {
            ProductBarcodesPanel {
                key: "{barcode_panel_key}",
                product_id: id,
                revision,
                admin: user.is_admin(),
                sku_id: bound_sku().map(|sku| sku.id),
            }
        }
        section { class: "panel",
            div { class: "panel-header",
                h3 { "单位与换算率" }
                if user.is_admin() {
                    button { class: "primary", onclick: move |_| show_unit.set(Some(None)), "新增单位" }
                }
            }
            div { class: "table-wrap", table {
                thead { tr { th { "单位" } th { "换算率" } th { "类型" } th { "状态" } th { "操作" } } }
                tbody {
                    if units_loading() {
                        tr { td { colspan: "5", class: "muted", "正在加载单位…" } }
                    } else {
                        for unit in units() {
                            tr { key: "{unit.id}",
                                td { "{unit.name}" }
                                td { "{unit.factor_to_base}" }
                                td { if unit.is_base { "基准单位" } else { "辅助单位" } }
                                td { span { class: if unit.active { "tag green" } else { "tag" }, if unit.active { "启用" } else { "停用" } } }
                                td { if user.is_admin() {
                                    button { class: "ghost", onclick: {
                                        let unit = unit.clone();
                                        move |_| show_unit.set(Some(Some(unit.clone())))
                                    }, "编辑" }
                                } }
                            }
                        }
                    }
                }
            } }
            p { class: "muted", "基准数量 = 输入数量 × 换算率。基准单位名称可编辑，换算率固定为 1；历史订单继续使用保存的快照。" }
            if let Some(value) = show_unit() {
                UnitEditor {
                    product_id: id, value,
                    on_close: move |_| show_unit.set(None),
                    on_saved: move |message| { show_unit.set(None); revision.set(revision() + 1); on_saved.call(message); },
                }
            }
        }
        section { class: "panel",
            div { class: "panel-header",
                h3 { "商品往来单位关系" }
                if user.is_admin() {
                    button { class: "primary", onclick: move |_| show_link.set(Some(None)), "维护商品关系" }
                }
            }
            div { class: "tabs",
                button { class: if relation_tab() == "supplier" { "active" } else { "" }, onclick: move |_| relation_tab.set("supplier".into()), "供应商关系" }
                button { class: if relation_tab() == "customer" { "active" } else { "" }, onclick: move |_| relation_tab.set("customer".into()), "客户关系" }
            }
            div { class: "table-wrap", table {
                thead { tr { th { "往来单位" } th { "专属名称" } th { "专属编码" } th { "物料关联" } th { "状态" } th { "操作" } } }
                tbody {
                    if links_loading() {
                        tr { td { colspan: "6", class: "muted", "正在加载商品关系…" } }
                    } else {
                        for link in links().into_iter().filter(|link| link.partner_role == relation_tab()) {
                            tr { key: "{link.id}",
                                td { { if partners_loading() { "正在加载往来单位…".to_string() } else { link_partner_label(&partners(), link.partner_id, &link.partner_role) } } }
                                td { {link.product_name.clone().unwrap_or_else(|| "—".into())} }
                                td { {link.product_code.clone().unwrap_or_else(|| "—".into())} }
                                td { class: "muted", {link.goods_id.map(|id| id.to_string()[..8].to_string()).unwrap_or_else(|| "未绑定".into())} }
                                td { span { class: if link.active { "tag green" } else { "tag" }, if link.active { "启用" } else { "停用" } } }
                                td { if user.is_admin() { div { class: "actions",
                                    button { class: "ghost", onclick: {
                                        let link = link.clone();
                                        move |_| show_link.set(Some(Some(link.clone())))
                                    }, "编辑" }
                                    button { class: "danger", onclick: {
                                        let link = link.clone();
                                        move |_| { delete_link_error.set(None); confirm_delete_link.set(Some(link.clone())); }
                                    }, "删除" }
                                } } }
                            }
                        }
                    }
                }
            } }
        }
        if let Some(value) = show_link() {
            LinkEditor {
                product_id: id, value, partners: partners(),
                on_close: move |_| show_link.set(None),
                on_saved: move |message| { show_link.set(None); revision.set(revision() + 1); on_saved.call(message); },
                on_clear_notice,
            }
        }
        if let Some(link) = confirm_delete_link() {
            ConfirmDialog {
                title: "物理删除商品关系".to_string(),
                message: format!(
                    "将物理删除该别名（{} / {}），删除后无法恢复。确认继续吗？",
                    link.product_name.clone().unwrap_or_else(|| "无名称".into()),
                    link.product_code.clone().unwrap_or_else(|| "无编码".into()),
                ),
                confirm_label: "确认删除".to_string(),
                busy: delete_link_busy(),
                error: delete_link_error(),
                on_cancel: move |_| { confirm_delete_link.set(None); delete_link_error.set(None); },
                on_confirm: {
                    let link_id = link.id;
                    move |_| {
                        delete_link_busy.set(true);
                        delete_link_error.set(None);
                        spawn(async move {
                            match ApiClient::new().delete_product_partner_link(link_id).await {
                                Ok(()) => {
                                    delete_link_busy.set(false);
                                    confirm_delete_link.set(None);
                                    revision.set(revision() + 1);
                                    on_saved.call("商品关系已删除".into());
                                }
                                Err(message) => {
                                    delete_link_busy.set(false);
                                    delete_link_error.set(Some(message));
                                }
                            }
                        });
                    }
                },
            }
        }
        if let Some(item) = product() {
            if binding_loaded() && binding_error().is_none() {
                NamingPanel {
                    key: "{alias_panel_key}",
                    owner: "products",
                    id: item.id,
                    alias_type: "name",
                    display_name: item.display_name.clone(),
                    display_sort_order: item.display_alias_sort_order,
                    revision,
                    admin: user.is_admin(),
                    aggregate_goods_id: shared_goods().map(|goods| goods.id),
                    current_product_id: Some(item.id),
                    on_alias_changed,
                }
            }
        }
        if let Some(src) = preview_image() {
            ImageLightbox { src, on_close: move |_| preview_image.set(None) }
        }
    }
}

/// 图片大图预览：点击遮罩或关闭按钮收起，支持任意 URL 图片。
#[component]
pub(super) fn ImageLightbox(src: String, on_close: EventHandler<()>) -> Element {
    rsx! {
        div {
            class: "image-lightbox",
            onclick: move |_| on_close.call(()),
            img {
                class: "image-lightbox-img",
                src: "{src}",
                alt: "商品大图",
                onclick: move |event: Event<MouseData>| event.stop_propagation(),
            }
            button {
                r#type: "button",
                class: "image-lightbox-close",
                onclick: move |_| on_close.call(()),
                "×"
            }
        }
    }
}

/// 图片输入：既可粘贴外链 URL，也可从本地选择 PNG/JPG/GIF/WebP 图片。
/// 本地图片会转为 data URL 提交，因此后端无需额外的文件存储服务。
/// 本地图片拖拽进入/离开的深度，避免经过子元素时高亮闪烁。
fn drag_state(entered: bool, depth: i32) -> i32 {
    if entered {
        depth + 1
    } else {
        (depth - 1).max(0)
    }
}

#[component]
pub(super) fn ImageUrlField(value: Signal<String>, #[props(default)] disabled: bool) -> Element {
    let mut value = value;
    let mut local_error = use_signal(|| None::<String>);
    let mut drag_depth = use_signal(|| 0_i32);
    let dragging = drag_depth() > 0;
    let current = value();
    rsx! {
        div { class: if dragging { "image-field span-2 dragging" } else { "image-field span-2" },
            span { class: "image-field-label", "商品图片" }
            div {
                class: "image-field-body",
                ondragenter: move |event: Event<DragData>| {
                    event.prevent_default();
                    if !disabled { drag_depth.set(drag_state(true, drag_depth())); }
                },
                ondragover: move |event: Event<DragData>| event.prevent_default(),
                ondragleave: move |event: Event<DragData>| {
                    event.prevent_default();
                    if !disabled { drag_depth.set(drag_state(false, drag_depth())); }
                },
                ondrop: move |event: Event<DragData>| {
                    event.prevent_default();
                    if disabled { return; }
                    drag_depth.set(0);
                    let files = event.data().data_transfer().files();
                    let Some(file) = files.first().cloned() else {
                        local_error.set(Some("未检测到拖入的文件".into()));
                        return;
                    };
                    apply_image_file(file, value, local_error);
                },
                div { class: "image-field-preview",
                    if current.is_empty() {
                        span { class: "image-field-empty", if dragging { "松开以选择图片" } else { "暂无图片" } }
                    } else {
                        img { src: "{current}", alt: "图片预览" }
                    }
                }
                div { class: "image-field-controls",
                    input {
                        r#type: "text",
                        placeholder: "https://… 粘贴图片链接",
                        value: "{current}",
                        disabled,
                        oninput: move |event| { value.set(event.value()); local_error.set(None); },
                    }
                    div { class: "image-field-actions",
                        label { class: if disabled { "image-field-upload disabled" } else { "image-field-upload" },
                            "选择本地图片"
                            input {
                                r#type: "file",
                                disabled,
                                accept: "image/png,image/jpeg,image/gif,image/webp,image/bmp",
                                onchange: move |event: Event<FormData>| {
                                    let Some(file) = event.data().files().first().cloned() else { return; };
                                    apply_image_file(file, value, local_error);
                                },
                            }
                        }
                        if !current.is_empty() {
                            button {
                                r#type: "button",
                                class: "ghost",
                                disabled,
                                onclick: move |_| { value.set(String::new()); local_error.set(None); },
                                "移除图片"
                            }
                        }
                    }
                    p { class: "image-field-hint", "支持 PNG / JPG / GIF / WebP，可直接把图片拖拽到此处" }
                    if let Some(message) = local_error() { div { class: "alert error", "{message}" } }
                }
            }
        }
    }
}

/// 校验图片文件并读取为 data URL 写入 value；文件选择与拖拽上传共用。
fn apply_image_file(
    file: FileData,
    mut value: Signal<String>,
    mut local_error: Signal<Option<String>>,
) {
    let name = file.name();
    let content_type = file.content_type();
    let size = file.size();
    if !is_supported_image(&name, content_type.as_deref()) {
        local_error.set(Some("仅支持 PNG / JPG / GIF / WebP / BMP 图片".into()));
        return;
    }
    if size > 1_500_000 {
        local_error.set(Some("图片过大，请选择 1.5MB 以内的图片".into()));
        return;
    }
    spawn(async move {
        match file.read_bytes().await {
            Ok(bytes) => {
                if bytes.is_empty() {
                    local_error.set(Some("图片内容为空".into()));
                    return;
                }
                let mime = content_type.unwrap_or_else(|| guess_image_mime(&name).to_string());
                value.set(format!("data:{mime};base64,{}", base64_encode(&bytes)));
                local_error.set(None);
            }
            Err(err) => local_error.set(Some(format!("读取图片失败：{err}"))),
        }
    });
}

fn is_supported_image(name: &str, content_type: Option<&str>) -> bool {
    if let Some(mime) = content_type {
        if mime.starts_with("image/") {
            return true;
        }
    }
    let lower = name.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn guess_image_mime(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".bmp") {
        "image/bmp"
    } else {
        "image/png"
    }
}

/// 手写 base64 编码，避免为前端额外引入依赖。
fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        output.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        output.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            output.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            output.push('=');
        }
        if chunk.len() > 2 {
            output.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            output.push('=');
        }
    }
    output
}

fn partner_name(partners: &[PartnerDto], id: Uuid) -> String {
    partners
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.display_name.clone())
        .unwrap_or_else(|| crate::app::short_id(id))
}

/// 商品关系中的往来单位展示：为空表示对整角色生效。
fn link_partner_label(partners: &[PartnerDto], partner_id: Option<Uuid>, role: &str) -> String {
    match partner_id {
        Some(id) => partner_name(partners, id),
        None if role == "customer" => "全部客户".into(),
        None => "全部供应商".into(),
    }
}

#[component]
pub(super) fn ProductEditor(
    item: ProductDto,
    categories: Vec<CategoryDto>,
    on_close: EventHandler<()>,
    on_saved: EventHandler<ProductDto>,
) -> Element {
    let mut name = use_signal(|| item.name.clone());
    let mut specification = use_signal(|| item.specification.clone().unwrap_or_default());
    let mut unit = use_signal(|| item.unit.clone());
    let mut image_url = use_signal(|| item.image_url.clone().unwrap_or_default());
    let mut category_id = use_signal(|| {
        item.category_id
            .map(|id| id.to_string())
            .unwrap_or_default()
    });
    let mut active = use_signal(|| item.active);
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
    let mut error = use_signal(|| None::<String>);
    let mut shared_goods = use_signal(|| None::<GoodsDto>);
    let mut initial_shared = use_signal(|| None::<GoodsDto>);
    let mut binding_loaded = use_signal(|| false);
    let mut binding_error = use_signal(|| None::<String>);

    // 列表接口不返回图片（避免较大的 data URL 撑大列表响应），编辑时按需拉取完整商品补齐图片。
    let product_id = item.id;
    use_effect(move || {
        binding_loaded.set(false);
        binding_error.set(None);
        shared_goods.set(None);
        initial_shared.set(None);
        spawn(async move {
            let api = ApiClient::new();
            match api.product(product_id).await {
                Ok(full) => {
                    if image_url.peek().is_empty() {
                        image_url.set(full.image_url.unwrap_or_default());
                    }
                }
                Err(message) => {
                    binding_error.set(Some(format!("无法读取完整旧商品资料：{message}")));
                }
            }
            let bindings = match api.product_sku_bindings().await {
                Ok(items) => items,
                Err(message) => {
                    binding_error.set(Some(format!("无法核对 SKU 绑定：{message}")));
                    binding_loaded.set(true);
                    return;
                }
            };
            let Some(binding) = bindings
                .into_iter()
                .find(|value| value.product_id == product_id)
            else {
                binding_loaded.set(true);
                return;
            };
            let sku = match api.sku_detail(binding.sku_id).await {
                Ok(value) => value,
                Err(message) => {
                    binding_error.set(Some(format!("无法读取绑定 SKU：{message}")));
                    binding_loaded.set(true);
                    return;
                }
            };
            let goods = match api.goods_detail(sku.goods_id).await {
                Ok(value) => value,
                Err(message) => {
                    binding_error.set(Some(format!("无法读取共享物料：{message}")));
                    binding_loaded.set(true);
                    return;
                }
            };
            name.set(goods.name.clone());
            specification.set(goods.spec_base.clone().unwrap_or_default());
            unit.set(goods.base_unit_name.clone());
            active.set(goods.active);
            category_id.set(
                goods
                    .category_id
                    .map(|id| id.to_string())
                    .unwrap_or_default(),
            );
            image_url.set(goods.image_url.clone().unwrap_or_default());
            purchase_price.set(
                goods
                    .reference_purchase_price
                    .map(|value| value.normalize().to_string())
                    .unwrap_or_default(),
            );
            sale_price.set(
                goods
                    .reference_sale_price
                    .map(|value| value.normalize().to_string())
                    .unwrap_or_default(),
            );
            initial_shared.set(Some(goods.clone()));
            shared_goods.set(Some(goods));
            binding_loaded.set(true);
        });
    });

    rsx! {
        form { class: "panel",
            onsubmit: move |event| {
                event.prevent_default();
                if !binding_loaded() {
                    error.set(Some("正在核对 SKU 绑定，请稍候再保存".into()));
                    return;
                }
                if binding_error().is_some() {
                    error.set(Some("共享资料尚未核对成功，请刷新后重试".into()));
                    return;
                }
                let reference_purchase_price =
                    match parse_price_field("参考进价", &purchase_price()) {
                        Ok(value) => value,
                        Err(message) => { error.set(Some(message)); return; }
                    };
                let reference_sale_price = match parse_price_field("参考售价", &sale_price()) {
                    Ok(value) => value,
                    Err(message) => { error.set(Some(message)); return; }
                };
                let mut attributes = item.attributes.clone();
                attributes.reference_purchase_price = reference_purchase_price;
                attributes.reference_sale_price = reference_sale_price;
                let submitted_specification = optional(specification());
                let submitted_image = optional(image_url());
                let submitted_category = optional_uuid(&category_id());
                let sync_fields = initial_shared().map(|initial| {
                    let mut fields = Vec::new();
                    if initial.name != name().trim() {
                        fields.push("name".to_string());
                    }
                    if initial.base_unit_name != unit().trim() {
                        fields.push("unit".to_string());
                    }
                    if initial.active != active() {
                        fields.push("active".to_string());
                    }
                    if initial.spec_base != submitted_specification {
                        fields.push("specification".to_string());
                    }
                    if initial.category_id != submitted_category {
                        fields.push("category_id".to_string());
                    }
                    if initial.image_url != submitted_image {
                        fields.push("image_url".to_string());
                    }
                    if initial.reference_purchase_price.map(|value| value.normalize())
                        != reference_purchase_price.map(|value| value.normalize())
                    {
                        fields.push("reference_purchase_price".to_string());
                    }
                    if initial.reference_sale_price.map(|value| value.normalize())
                        != reference_sale_price.map(|value| value.normalize())
                    {
                        fields.push("reference_sale_price".to_string());
                    }
                    fields
                });
                let request = UpdateProductRequest {
                    name: name().trim().into(), specification: submitted_specification,
                    unit: unit().trim().to_string(), active: active(),
                    image_url: submitted_image,
                    category_id: submitted_category, attributes: Some(attributes),
                    sync_to_goods: shared_goods().is_some(),
                    sync_goods_fields: sync_fields,
                };
                spawn(async move {
                    match ApiClient::new().update_product(item.id, request).await {
                        Ok(saved) => on_saved.call(saved),
                        Err(message) => error.set(Some(message)),
                    }
                });
            },
            div { class: "panel-header", h3 { "编辑商品" } }
            if let Some(message) = binding_error() { div { class: "alert error", "{message}" } }
            if let Some(goods) = shared_goods() {
                p { class: "muted", "名称、单位、启停、规格、分类、图片与参考价均以共享物料 {goods.goods_code} 为准；勾选变化的字段会在保存后同步，并影响该物料下的其他旧商品。单位仅同步仍使用旧基准单位且换算率为 1 的 SKU，独立包装单位保持不变。" }
            } else if binding_error().is_some() {
                p { class: "muted", "绑定与共享物料未核对成功，当前禁止保存，避免用旧商品残留值覆盖共享资料。" }
            } else if binding_loaded() {
                p { class: "muted", "该旧商品尚未绑定 SKU，规格、分类、图片与参考价暂存于旧商品资料。可先在“商品关联”生成或选择 SKU，再使用共享物料字段。" }
            } else {
                p { class: "muted", "正在核对 SKU 绑定与共享物料…" }
            }
            div { class: "product-edit-grid",
                label { "名称" input { value: "{name}", oninput: move |event| name.set(event.value()) } }
                label { "规格" input { value: "{specification}", oninput: move |event| specification.set(event.value()) } }
                label { "基准单位" input { class: "unit-input", value: "{unit}", placeholder: "件", oninput: move |event| unit.set(event.value()) } }
                label { "分类" CategorySelect { categories, value: category_id(), on_change: move |id| category_id.set(id) } }
                label { "参考进价" input { r#type: "number", step: "0.0001", min: "0", placeholder: "0.00", value: "{purchase_price}", oninput: move |event| purchase_price.set(event.value()) } }
                label { "参考售价" input { r#type: "number", step: "0.0001", min: "0", placeholder: "0.00", value: "{sale_price}", oninput: move |event| sale_price.set(event.value()) } }
                label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用" }
                ImageUrlField { value: image_url }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions",
                button { r#type: "button", class: "ghost", onclick: move |_| on_close.call(()), "关闭" }
                button { class: "primary", disabled: !binding_loaded() || binding_error().is_some(), "保存商品" }
            }
        }
    }
}

#[component]
fn UnitEditor(
    product_id: Uuid,
    value: Option<ProductUnitDto>,
    on_close: EventHandler<()>,
    on_saved: EventHandler<String>,
) -> Element {
    let mut name = use_signal(|| {
        value
            .as_ref()
            .map(|item| item.name.clone())
            .unwrap_or_default()
    });
    let mut factor = use_signal(|| {
        value
            .as_ref()
            .map(|item| item.factor_to_base.to_string())
            .unwrap_or_default()
    });
    let mut active = use_signal(|| value.as_ref().map(|item| item.active).unwrap_or(true));
    let mut error = use_signal(|| None::<String>);
    let unit_id = value.as_ref().map(|item| item.id);
    let is_base = value.as_ref().map(|item| item.is_base).unwrap_or(false);

    rsx! {
        form { class: "unit-edit-embed",
            onsubmit: move |event| {
                event.prevent_default();
                let factor = match factor().parse::<Decimal>() {
                    Ok(value) if value > Decimal::ZERO => value,
                    _ => { error.set(Some("换算率必须是大于 0 的定点数".into())); return; }
                };
                if is_base && factor != Decimal::ONE { error.set(Some("基准单位换算率固定为 1".into())); return; }
                spawn(async move {
                    let result = if let Some(unit_id) = unit_id {
                        ApiClient::new().update_product_unit(product_id, unit_id, UpdateProductUnitRequest {
                            name: name().trim().into(), factor_to_base: factor, active: active(),
                        }).await
                    } else {
                        ApiClient::new().create_product_unit(product_id, CreateProductUnitRequest {
                            name: name().trim().into(), factor_to_base: factor,
                        }).await
                    };
                    match result {
                        Ok(_) => on_saved.call("单位已保存".into()),
                        Err(message) => error.set(Some(message)),
                    }
                });
            },
            div { class: "panel-header", h3 { if unit_id.is_some() { "编辑单位" } else { "新增单位" } } small { class: "muted", if is_base { "（基准单位）" } else { "" } } button { r#type: "button", class: "close-btn", onclick: move |_| on_close.call(()), "关闭" } }
            div { class: "form-grid",
                label { "单位名称" input { value: "{name}", oninput: move |event| name.set(event.value()) } }
                label { "相对基准单位换算率" input { value: "{factor}", disabled: is_base, oninput: move |event| factor.set(event.value()) } }
                if !is_base { label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用" } }
            }
            p { class: "muted", if is_base { "基准单位名称可修改，换算率固定为 1 且必须保持启用。" } else { "例如 1 箱 = 12 个，则\"箱\"的换算率为 12。已被单据引用的单位只能停用，不能删除。" } }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            button { class: "primary", "保存单位" }
        }
    }
}

#[component]
fn LinkEditor(
    product_id: Uuid,
    value: Option<ProductPartnerLinkDto>,
    partners: Vec<PartnerDto>,
    on_close: EventHandler<()>,
    on_saved: EventHandler<String>,
    on_clear_notice: EventHandler<()>,
) -> Element {
    let link_id = value.as_ref().map(|item| item.id);
    // 同物料共享关系可能来自另一旧商品；编辑时保留记录原有的 product_id。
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
    let existing_partner_id = value.as_ref().and_then(|item| item.partner_id);
    let partner_options: Vec<_> = partners
        .iter()
        .filter(|partner| {
            (partner.active && partner.roles.iter().any(|item| item == &role()))
                || existing_partner_id == Some(partner.id)
        })
        .cloned()
        .collect();

    rsx! {
        form { class: "panel",
            onsubmit: move |event| {
                event.prevent_default();
                on_clear_notice.call(());
                let partner_id = optional_uuid(&partner_id());
                let request = UpdateProductPartnerLinkRequest {
                    product_id: linked_product_id, partner_id, partner_role: role(),
                    product_name: optional(product_name()), product_code: optional(product_code()), active: active(),
                };
                spawn(async move {
                    let result = if let Some(link_id) = link_id {
                        ApiClient::new().update_product_partner_link(link_id, request).await
                    } else {
                        ApiClient::new().create_product_partner_link(CreateProductPartnerLinkRequest {
                            product_id: request.product_id, partner_id: request.partner_id,
                            partner_role: request.partner_role, product_name: request.product_name,
                            product_code: request.product_code,
                        }).await
                    };
                    match result {
                        Ok(_) => on_saved.call("商品关系已保存".into()),
                        Err(message) => error.set(Some(message)),
                    }
                });
            },
            div { class: "panel-header", h3 { if link_id.is_some() { "编辑商品关系" } else { "新增商品关系" } } button { r#type: "button", class: "close-btn", onclick: move |_| on_close.call(()), "关闭" } }
            div { class: "form-grid",
                label { "关系角色"
                    select { disabled: link_id.is_some(), onchange: move |event| role.set(event.value()),
                        option { value: "supplier", selected: role() == "supplier", "供应商侧" }
                        option { value: "customer", selected: role() == "customer", "客户侧" }
                    }
                }
                label { "往来单位"
                    select { disabled: link_id.is_some(), onchange: move |event| partner_id.set(event.value()),
                        option { value: "", selected: partner_id().is_empty(), "全部该角色往来单位（不限具体单位）" }
                        for partner in partner_options {
                            option {
                                key: "{partner.id}",
                                value: "{partner.id}",
                                selected: partner_id() == partner.id.to_string(),
                                "{partner.display_name}（{partner.code}）"
                            }
                        }
                    }
                }
                label { "该单位使用的商品名称（可选）" input { value: "{product_name}", oninput: move |event| product_name.set(event.value()) } }
                label { "该单位使用的商品编码（可选）" input { value: "{product_code}", oninput: move |event| product_code.set(event.value()) } }
                label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用" }
            }
            p { class: "muted", "不选择具体往来单位时，该别名对整个角色生效；选择具体单位时仅对该单位生效。同一商品编码可保存多条别名，建单时优先使用具体单位、再回退角色级别名。" }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            button { class: "primary", "保存关系" }
        }
    }
}

#[component]
pub(super) fn CategorySelect(
    categories: Vec<CategoryDto>,
    value: String,
    on_change: EventHandler<String>,
) -> Element {
    rsx! {
        select { value, onchange: move |event| on_change.call(event.value()),
            option { value: "", "未分类" }
            for (item, depth) in flatten_categories(&categories).into_iter().filter(|(item, _)| item.active || value == item.id.to_string()) {
                option {
                    key: "{item.id}",
                    value: "{item.id}",
                    selected: value == item.id.to_string(),
                    disabled: !item.active,
                    {format!("{}　{}", depth, item.name)}
                    if !item.active { "（已停用）" }
                }
            }
        }
    }
}

#[component]
pub(super) fn PartnerDetail(
    id: Uuid,
    user: CurrentUser,
    editing: bool,
    on_edit_cancel: EventHandler<()>,
    on_saved: EventHandler<String>,
) -> Element {
    let mut item = use_signal(|| None::<PartnerDto>);
    let mut categories = use_signal(Vec::<CategoryDto>::new);
    let mut revision = use_signal(|| 0_u64);
    let mut error = use_signal(|| None::<String>);

    use_effect(move || {
        let _ = revision();
        spawn(async move {
            let api = ApiClient::new();
            match api.partner(id).await {
                Ok(value) => item.set(Some(value)),
                Err(message) => error.set(Some(message)),
            }
            if let Ok(items) = api.categories("partner").await {
                categories.set(items);
            }
        });
    });

    rsx! {
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        if let Some(value) = item() {
            div { class: "detail-grid",
                div { class: "detail-item", small { "编码" } strong { "{value.code}" } }
                div { class: "detail-item", small { "对外展示 / 打印名称" } strong { "{value.display_name}" } }
                if value.display_name != value.name { div { class: "detail-item", small { "主名称" } "{value.name}" } }
                div { class: "detail-item", small { "角色" } "{role_names(&value.roles)}" }
                div { class: "detail-item", small { "分类" } "{category_name(&categories(), value.category_id)}" }
            }
            NamingPanel { owner: "partners", id, alias_type: "name", display_name: value.display_name.clone(), display_sort_order: value.display_alias_sort_order, revision, admin: user.is_admin(), on_alias_changed: move || {} }
            NamingPanel { owner: "partners", id, alias_type: "code", display_name: String::new(), display_sort_order: None, revision, admin: user.is_admin(), on_alias_changed: move || {} }
        }
        if editing {
            if let Some(value) = item() {
                PartnerEditor {
                    item: value, categories: categories(),
                    on_close: move |_| on_edit_cancel.call(()),
                    on_saved: move |message| { revision.set(revision() + 1); on_saved.call(message); },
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
fn PartnerEditor(
    item: PartnerDto,
    categories: Vec<CategoryDto>,
    on_close: EventHandler<()>,
    on_saved: EventHandler<String>,
) -> Element {
    let mut name = use_signal(|| item.name.clone());
    let mut contact = use_signal(|| item.contact_name.clone().unwrap_or_default());
    let mut phone = use_signal(|| item.phone.clone().unwrap_or_default());
    let mut category_id = use_signal(|| {
        item.category_id
            .map(|id| id.to_string())
            .unwrap_or_default()
    });
    let mut supplier = use_signal(|| item.roles.iter().any(|role| role == "supplier"));
    let mut customer = use_signal(|| item.roles.iter().any(|role| role == "customer"));
    let mut active = use_signal(|| item.active);
    let mut error = use_signal(|| None::<String>);

    rsx! {
        form { class: "panel",
            onsubmit: move |event| {
                event.prevent_default();
                let mut roles = Vec::new();
                if supplier() { roles.push("supplier".into()); }
                if customer() { roles.push("customer".into()); }
                if roles.is_empty() { error.set(Some("至少选择供应商或客户角色".into())); return; }
                let request = UpdatePartnerRequest {
                    name: name().trim().into(), contact_name: optional(contact()), phone: optional(phone()),
                    active: active(), roles: Some(roles), category_id: optional_uuid(&category_id()),
                    attributes: Some(item.attributes.clone()),
                };
                spawn(async move {
                    match ApiClient::new().update_partner(item.id, request).await {
                        Ok(_) => on_saved.call("往来单位已更新".into()),
                        Err(message) => error.set(Some(message)),
                    }
                });
            },
            div { class: "panel-header", h3 { "编辑往来单位" } button { r#type: "button", class: "close-btn", onclick: move |_| on_close.call(()), "关闭" } }
            div { class: "form-grid",
                label { "名称" input { value: "{name}", oninput: move |event| name.set(event.value()) } }
                label { "联系人" input { value: "{contact}", oninput: move |event| contact.set(event.value()) } }
                label { "电话" input { value: "{phone}", oninput: move |event| phone.set(event.value()) } }
                label { "分类" CategorySelect { categories, value: category_id(), on_change: move |id| category_id.set(id) } }
                label { class: "check-line", input { r#type: "checkbox", checked: supplier(), onchange: move |event| supplier.set(event.checked()) } "供应商" }
                label { class: "check-line", input { r#type: "checkbox", checked: customer(), onchange: move |event| customer.set(event.checked()) } "客户" }
                label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用" }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            button { class: "primary", "保存往来单位" }
        }
    }
}

#[component]
pub(super) fn WarehouseDetail(
    id: Uuid,
    user: CurrentUser,
    editing: bool,
    on_edit_cancel: EventHandler<()>,
    on_saved: EventHandler<String>,
) -> Element {
    let mut item = use_signal(|| None::<WarehouseDto>);
    let mut categories = use_signal(Vec::<CategoryDto>::new);
    let mut revision = use_signal(|| 0_u64);
    let mut error = use_signal(|| None::<String>);

    use_effect(move || {
        let _ = revision();
        spawn(async move {
            let api = ApiClient::new();
            match api.warehouse(id).await {
                Ok(value) => item.set(Some(value)),
                Err(message) => error.set(Some(message)),
            }
            if let Ok(items) = api.categories("warehouse").await {
                categories.set(items);
            }
        });
    });

    rsx! {
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        if let Some(value) = item() {
            div { class: "detail-grid",
                div { class: "detail-item", small { "编码" } strong { "{value.code}" } }
                div { class: "detail-item", small { "对外展示 / 打印名称" } strong { "{value.display_name}" } }
                if value.display_name != value.name { div { class: "detail-item", small { "主名称" } "{value.name}" } }
                div { class: "detail-item", small { "分类" } "{category_name(&categories(), value.category_id)}" }
            }
            NamingPanel { owner: "warehouses", id, alias_type: "name", display_name: value.display_name.clone(), display_sort_order: value.display_alias_sort_order, revision, admin: user.is_admin(), on_alias_changed: move || {} }
        }
        if editing {
            if let Some(value) = item() {
                WarehouseEditor {
                    item: value, categories: categories(),
                    on_close: move |_| on_edit_cancel.call(()),
                    on_saved: move |message| { revision.set(revision() + 1); on_saved.call(message); },
                }
            }
        }
    }
}

#[component]
fn WarehouseEditor(
    item: WarehouseDto,
    categories: Vec<CategoryDto>,
    on_close: EventHandler<()>,
    on_saved: EventHandler<String>,
) -> Element {
    let mut name = use_signal(|| item.name.clone());
    let mut address = use_signal(|| item.address.clone().unwrap_or_default());
    let mut category_id = use_signal(|| {
        item.category_id
            .map(|id| id.to_string())
            .unwrap_or_default()
    });
    let mut active = use_signal(|| item.active);
    let mut error = use_signal(|| None::<String>);

    rsx! {
        form { class: "panel",
            onsubmit: move |event| {
                event.prevent_default();
                let request = UpdateWarehouseRequest {
                    name: name().trim().into(), address: optional(address()),
                    category_id: optional_uuid(&category_id()), active: active(),
                    attributes: Some(item.attributes.clone()),
                };
                spawn(async move {
                    match ApiClient::new().update_warehouse(item.id, request).await {
                        Ok(_) => on_saved.call("仓库已更新".into()),
                        Err(message) => error.set(Some(message)),
                    }
                });
            },
            div { class: "panel-header", h3 { "编辑仓库" } button { r#type: "button", class: "close-btn", onclick: move |_| on_close.call(()), "关闭" } }
            div { class: "form-grid",
                label { "名称" input { value: "{name}", oninput: move |event| name.set(event.value()) } }
                label { "地址" input { value: "{address}", oninput: move |event| address.set(event.value()) } }
                label { "分类" CategorySelect { categories, value: category_id(), on_change: move |id| category_id.set(id) } }
                label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用" }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            button { class: "primary", "保存仓库" }
        }
    }
}
