use dioxus::prelude::*;
use jxc_contracts::{CurrentUser, MasterDataAuditLogDto, Page};
use serde_json::Value;
use uuid::Uuid;

use crate::{api::ApiClient, layout::Pagination};

const PAGE_LIMIT: i64 = 25;
const TARGET_TYPES: &[(&str, &str)] = &[
    ("goods", "物料"),
    ("sku", "SKU"),
    ("product", "旧商品"),
    ("product_barcode", "旧商品条码"),
    ("product_alias", "旧商品别名"),
    ("product_partner_link", "商品往来关系"),
    ("price_strategy", "价格策略"),
    ("product_scale_code", "电子秤 PLU"),
];

#[component]
pub fn MasterDataAuditPage(user: CurrentUser) -> Element {
    let is_admin = user.is_admin();
    let tz_offset = use_context::<Signal<i64>>();
    let mut target_type = use_signal(String::new);
    let mut target_id_input = use_signal(String::new);
    let mut operator_id_input = use_signal(String::new);
    let mut target_id = use_signal(|| None::<Uuid>);
    let mut operator_user_id = use_signal(|| None::<Uuid>);
    let mut offset = use_signal(|| 0_i64);
    let mut revision = use_signal(|| 0_u64);
    let mut generation = use_signal(|| 0_u64);
    let mut page = use_signal(|| empty_page());
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut expanded = use_signal(|| None::<Uuid>);

    use_effect(move || {
        if !is_admin {
            return;
        }
        let _ = revision();
        let kind = target_type();
        let target = target_id();
        let operator = operator_user_id();
        let current_offset = offset();
        let request_generation = *generation.peek() + 1;
        generation.set(request_generation);
        loading.set(true);
        error.set(None);
        spawn(async move {
            let result = ApiClient::new()
                .master_data_audit_page(
                    Some(kind.as_str()),
                    target,
                    operator,
                    PAGE_LIMIT,
                    current_offset,
                )
                .await;
            if *generation.peek() != request_generation {
                return;
            }
            match result {
                Ok(value) => page.set(value),
                Err(message) => {
                    page.set(empty_page());
                    error.set(Some(message));
                }
            }
            loading.set(false);
        });
    });

    let apply_filters = move |_| {
        let target = match parse_optional_uuid(&target_id_input(), "目标 ID") {
            Ok(value) => value,
            Err(message) => {
                error.set(Some(message));
                return;
            }
        };
        let operator = match parse_optional_uuid(&operator_id_input(), "操作人 ID") {
            Ok(value) => value,
            Err(message) => {
                error.set(Some(message));
                return;
            }
        };
        error.set(None);
        target_id.set(target);
        operator_user_id.set(operator);
        offset.set(0);
        revision.set(revision() + 1);
    };

    rsx! {
        div {
            class: "panel-header",
            div {
                h3 { "主数据审计" }
                span { class: "muted", "仅记录字段实际变化；审计记录只追加，不可修改或删除。图片内容不写入差异。" }
            }
            if is_admin {
                button {
                    class: "secondary",
                    onclick: move |_| revision.set(revision() + 1),
                    "刷新"
                }
            }
        }

        if !is_admin {
            div { class: "alert error", "仅管理员可以查看主数据审计记录。" }
        } else {
        div { class: "master-toolbar audit-filter-bar",
            select {
                value: "{target_type}",
                onchange: move |event| {
                    target_type.set(event.value());
                    offset.set(0);
                },
                option { value: "", "全部对象类型" }
                for (value, label) in TARGET_TYPES.iter() {
                    option { value: *value, selected: target_type() == *value, "{label}" }
                }
            }
            input {
                placeholder: "目标 ID（UUID，可选）",
                value: "{target_id_input}",
                oninput: move |event| target_id_input.set(event.value()),
            }
            input {
                placeholder: "操作人 ID（UUID，可选）",
                value: "{operator_id_input}",
                oninput: move |event| operator_id_input.set(event.value()),
            }
            button { class: "primary", onclick: apply_filters, "应用 ID 筛选" }
            button {
                class: "secondary",
                onclick: move |_| {
                    target_type.set(String::new());
                    target_id_input.set(String::new());
                    operator_id_input.set(String::new());
                    target_id.set(None);
                    operator_user_id.set(None);
                    offset.set(0);
                    revision.set(revision() + 1);
                },
                "清空"
            }
        }

        if let Some(message) = error() {
            div { class: "alert error", "{message}" }
        }

        div { class: "table-wrap",
            table { class: "data-table audit-table",
                thead { tr {
                    th { "时间" }
                    th { "操作人" }
                    th { "对象" }
                    th { "操作" }
                    th { "变化字段" }
                    th { "差异" }
                } }
                tbody {
                    if loading() {
                        tr { td { colspan: "6", class: "muted", "正在加载审计记录…" } }
                    } else if page().items.is_empty() {
                        tr { td { colspan: "6", class: "muted", "当前筛选条件下没有审计记录。" } }
                    }
                    for log in page().items {
                        tr { key: "{log.id}",
                            td { class: "audit-time", { audit_time(&log, tz_offset()) } }
                            td {
                                div { "{log.operator_name.clone().unwrap_or_else(|| \"未知用户\".into())}" }
                                if let Some(id) = log.operator_user_id {
                                    code { class: "audit-id", "{id}" }
                                }
                            }
                            td {
                                div { "{target_label(&log.target_type)}" }
                                if let Some(code) = log.target_code.clone() {
                                    code { "{code}" }
                                }
                                if let Some(name) = log.target_name.clone() {
                                    div { class: "muted", "{name}" }
                                }
                                code { class: "audit-id", "{log.target_id}" }
                            }
                            td { span { class: "filter-chip", "{operation_label(&log.operate_type)}" } }
                            td { "{log.changes.len()}" }
                            td {
                                button {
                                    class: "secondary compact",
                                    onclick: move |_| {
                                        if expanded() == Some(log.id) {
                                            expanded.set(None);
                                        } else {
                                            expanded.set(Some(log.id));
                                        }
                                    },
                                    if expanded() == Some(log.id) { "收起" } else { "查看差异" }
                                }
                            }
                        }
                        if expanded() == Some(log.id) {
                            tr { key: "{log.id}-diff", class: "audit-diff-row",
                                td { colspan: "6",
                                    if log.changes.is_empty() {
                                        div { class: "muted", "该记录没有字段差异。" }
                                    } else {
                                        div { class: "table-wrap",
                                            table { class: "data-table audit-diff-table",
                                                thead { tr { th { "字段" } th { "修改前" } th { "修改后" } } }
                                                tbody {
                                                    for change in log.changes {
                                                        tr { key: "{change.field}",
                                                            td { code { "{field_label(&change.field)}" } }
                                                            td { class: "audit-before", { format_value(&change.before) } }
                                                            td { class: "audit-after", { format_value(&change.after) } }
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
            }
        }

        Pagination {
            total: page().total,
            offset: page().offset,
            limit: page().limit.max(1),
            on_change: move |next| offset.set(next),
        }
        }
    }
}

fn empty_page() -> Page<MasterDataAuditLogDto> {
    Page {
        items: Vec::new(),
        total: 0,
        limit: PAGE_LIMIT,
        offset: 0,
    }
}

fn parse_optional_uuid(value: &str, label: &str) -> Result<Option<Uuid>, String> {
    let value = value.trim();
    if value.is_empty() {
        Ok(None)
    } else {
        Uuid::parse_str(value)
            .map(Some)
            .map_err(|_| format!("{label}不是有效的 UUID"))
    }
}

fn audit_time(log: &MasterDataAuditLogDto, offset_hours: i64) -> String {
    (log.created_at + chrono::Duration::hours(offset_hours))
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

fn operation_label(value: &str) -> &'static str {
    match value {
        "create" => "创建",
        "update" => "修改",
        "deactivate" => "停用",
        "activate" => "启用",
        "merge" => "合并",
        "bind" => "绑定",
        "delete" => "删除",
        _ => "未知操作",
    }
}

fn target_label(value: &str) -> &'static str {
    TARGET_TYPES
        .iter()
        .find(|(candidate, _)| *candidate == value)
        .map(|(_, label)| *label)
        .unwrap_or("其他主数据")
}

fn field_label(value: &str) -> String {
    let label = match value {
        "goods_code" => "物料编码",
        "name" => "名称",
        "spec_base" => "基本规格",
        "category_id" => "分类 ID",
        "base_unit_id" => "基准单位 ID",
        "image_url" => "图片",
        "has_batch" => "批次管理",
        "has_expire" => "有效期管理",
        "has_serial_number" => "序列号管理",
        "track_batch" => "批次管理",
        "track_expiry" => "有效期管理",
        "track_serial" => "序列号管理",
        "is_service" => "服务属性",
        "is_bom_root" => "BOM 根节点",
        "purchase_allowed" => "允许采购",
        "sales_allowed" => "允许销售",
        "production_consumable" => "生产耗材",
        "manufactured" => "自制",
        "track_inventory" => "管理库存",
        "allow_negative_stock" => "允许负库存",
        "reference_purchase_price" => "参考进价",
        "reference_sale_price" => "参考售价",
        "minimum_stock" => "最低库存",
        "maximum_stock" => "最高库存",
        "tax_rate" => "税率",
        "note" => "备注",
        "active" => "启用状态",
        "merged_to_goods_id" => "合并至物料",
        "sku_code" => "SKU 编码",
        "goods_id" => "所属物料",
        "package_spec" => "包装规格",
        "unit_id" => "交易单位 ID",
        "conversion_rate" => "换算率",
        "barcode" => "条码",
        "is_enabled" => "启用状态",
        "unit_name" => "单位名称",
        "sku_id" => "SKU ID",
        "product_id" => "旧商品 ID",
        "partner_id" => "往来单位 ID",
        "partner_role" => "往来单位角色",
        "product_name" => "往来单位商品名称",
        "product_code" => "往来单位商品编码",
        "owner_kind" => "别名归属类型",
        "owner_id" => "别名归属 ID",
        "alias_type" => "别名类型",
        "sort_order" => "排序",
        "source" => "来源",
        "code_type" => "条码类型",
        "code_value" => "条码值",
        "is_primary" => "主条码",
        "valid_from" => "生效日期",
        "valid_to" => "失效日期",
        "kind" => "策略类型",
        "price" => "价格",
        "effective_from" => "生效时间",
        "effective_to" => "失效时间",
        "remark" => "备注",
        "scale_device_id" => "电子秤 ID",
        "plu" => "PLU",
        other => return other.to_string(),
    };
    format!("{label}（{value}）")
}

fn format_value(value: &Value) -> String {
    match value {
        Value::Null => "空".into(),
        Value::Bool(true) => "是".into(),
        Value::Bool(false) => "否".into(),
        Value::String(value) => value.clone(),
        Value::Number(value) => value.to_string(),
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(value).unwrap_or_else(|_| "无法显示".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn optional_uuid_filter_rejects_malformed_values() {
        assert_eq!(parse_optional_uuid("", "目标 ID").unwrap(), None);
        let id = Uuid::now_v7();
        assert_eq!(
            parse_optional_uuid(&id.to_string(), "目标 ID").unwrap(),
            Some(id)
        );
        assert!(parse_optional_uuid("not-a-uuid", "目标 ID").is_err());
    }

    #[test]
    fn audit_values_are_human_readable_without_dumping_json_strings() {
        assert_eq!(format_value(&json!(null)), "空");
        assert_eq!(format_value(&json!(true)), "是");
        assert_eq!(format_value(&json!("新名称")), "新名称");
        assert_eq!(format_value(&json!(12.34)), "12.34");
    }

    #[test]
    fn known_fields_and_operations_have_chinese_labels() {
        assert_eq!(operation_label("deactivate"), "停用");
        assert_eq!(target_label("goods"), "物料");
        assert!(field_label("name").starts_with("名称"));
        assert_eq!(field_label("custom_field"), "custom_field");
    }
}
