use dioxus::prelude::*;
use jxc_contracts::{
    AttributeDefinitionDto, CreateAttributeDefinitionRequest, CurrentUser, GoodsAttributeValueDto,
    SetGoodsAttributeValueRequest, UpdateAttributeDefinitionRequest,
};
use uuid::Uuid;

use crate::api::ApiClient;

#[component]
pub(super) fn AttributeDefinitionsPage(
    user: CurrentUser,
    on_notice: EventHandler<String>,
) -> Element {
    let admin = user.is_admin();
    let mut definitions = use_signal(Vec::<AttributeDefinitionDto>::new);
    let mut values = use_signal(Vec::<GoodsAttributeValueDto>::new);
    let mut filter_status = use_signal(String::new);
    let mut filter_industry = use_signal(String::new);
    let mut code = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut value_type = use_signal(|| "text".to_string());
    let mut version = use_signal(|| "v1".to_string());
    let mut effective_from = use_signal(String::new);
    let mut max_length = use_signal(String::new);
    let mut options = use_signal(String::new);
    let mut industry_code = use_signal(String::new);
    let mut value_goods_id = use_signal(String::new);
    let mut value_definition_id = use_signal(String::new);
    let mut value_input = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut revision = use_signal(|| 0_u64);

    use_effect(move || {
        let _ = revision();
        let status = filter_status();
        let industry = filter_industry();
        spawn(async move {
            let api = ApiClient::new();
            match api
                .attribute_definitions(
                    if status.trim().is_empty() {
                        None
                    } else {
                        Some(&status)
                    },
                    if industry.trim().is_empty() {
                        None
                    } else {
                        Some(&industry)
                    },
                )
                .await
            {
                Ok(page) => definitions.set(page.items),
                Err(message) => {
                    definitions.set(Vec::new());
                    error.set(Some(message));
                }
            }
        });
    });

    let mut reload = move || revision.set(revision() + 1);
    let mut set_status = move |id: String, status: String| {
        let definition = definitions().into_iter().find(|item| item.id == id);
        let Some(definition) = definition else {
            return;
        };
        busy.set(true);
        error.set(None);
        spawn(async move {
            let request = UpdateAttributeDefinitionRequest {
                name: definition.name,
                version: definition.version,
                status,
                effective_from: definition.effective_from,
                effective_to: definition.effective_to,
                max_length: definition.max_length,
                options: definition.options,
                industry_code: definition.industry_code,
                remark: definition.remark,
            };
            match ApiClient::new()
                .update_attribute_definition(&definition.id, request)
                .await
            {
                Ok(_) => on_notice.call("属性定义状态已更新".into()),
                Err(message) => error.set(Some(message)),
            }
            busy.set(false);
            revision.set(revision() + 1);
        });
    };

    rsx! {
        div { class: "panel attribute-definitions",
            div { class: "panel-header",
                div {
                    h3 { "扩展配置与自定义属性" }
                    span { class: "muted", "强类型定义 → 版本/生效期/状态 → 商品属性值；行业扩展不直接写库存流水" }
                }
                button { class: "ghost", disabled: busy(), onclick: move |_| reload(), "刷新" }
            }
            div { class: "form-grid",
                label { "状态筛选"
                    select {
                        value: "{filter_status}",
                        oninput: move |event| filter_status.set(event.value()),
                        option { value: "", "全部" }
                        option { value: "draft", "草稿" }
                        option { value: "active", "启用" }
                        option { value: "disabled", "停用" }
                    }
                }
                label { "行业标识"
                    input {
                        value: "{filter_industry}",
                        placeholder: "如 sample / food",
                        oninput: move |event| filter_industry.set(event.value()),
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
                        if !definition_form_valid(&code(), &name(), &version(), &effective_from()) {
                            error.set(Some("编码、名称、版本和生效日期必须填写".into()));
                            return;
                        }
                        let request = CreateAttributeDefinitionRequest {
                            code: code(),
                            name: name(),
                            value_type: value_type(),
                            version: version(),
                            effective_from: effective_from(),
                            effective_to: None,
                            max_length: max_length().parse::<i32>().ok(),
                            options: options()
                                .split(',')
                                .map(str::trim)
                                .filter(|value| !value.is_empty())
                                .map(str::to_string)
                                .collect(),
                            industry_code: Some(industry_code()),
                            remark: None,
                        };
                        busy.set(true);
                        error.set(None);
                        spawn(async move {
                            match ApiClient::new().create_attribute_definition(request).await {
                                Ok(_) => {
                                    on_notice.call("属性定义已创建".into());
                                    revision.set(revision() + 1);
                                }
                                Err(message) => error.set(Some(message)),
                            }
                            busy.set(false);
                        });
                    },
                    label { "编码"
                        input { value: "{code}", oninput: move |event| code.set(event.value()) }
                    }
                    label { "名称"
                        input { value: "{name}", oninput: move |event| name.set(event.value()) }
                    }
                    label { "类型"
                        select {
                            value: "{value_type}",
                            oninput: move |event| value_type.set(event.value()),
                            for (value, label) in value_type_options() {
                                option { value: value, "{label}" }
                            }
                        }
                    }
                    label { "版本"
                        input { value: "{version}", oninput: move |event| version.set(event.value()) }
                    }
                    label { "生效日期"
                        input { r#type: "date", value: "{effective_from}", oninput: move |event| effective_from.set(event.value()) }
                    }
                    label { "最大长度"
                        input { value: "{max_length}", oninput: move |event| max_length.set(event.value()) }
                    }
                    label { "可选项（逗号分隔）"
                        input { value: "{options}", oninput: move |event| options.set(event.value()) }
                    }
                    label { "行业标识"
                        input { value: "{industry_code}", oninput: move |event| industry_code.set(event.value()) }
                    }
                    div { class: "form-actions",
                        button { class: "primary", disabled: busy(), "创建属性定义" }
                    }
                }
            }
            div { class: "table-wrap", table {
                thead { tr {
                    th { "编码" } th { "名称" } th { "类型" } th { "版本" }
                    th { "状态" } th { "生效期" } th { "行业" } th { "操作" }
                } }
                tbody {
                    for definition in definitions() {
                        tr { key: "{definition.id}",
                            td { "{definition.code}" }
                            td { "{definition.name}" }
                            td { "{definition.value_type}" }
                            td { "{definition.version}" }
                            td { "{definition.status}" }
                            td {
                                span { "{definition.effective_from}" }
                                if let Some(to) = definition.effective_to {
                                    span { " → {to}" }
                                }
                            }
                            td { "{definition.industry_code.clone().unwrap_or_default()}" }
                            td {
                                if admin {
                                    button {
                                        class: "ghost",
                                        disabled: busy() || definition.status == "active",
                                        onclick: {
                                            let id = definition.id.clone();
                                            move |_| set_status(id.clone(), "active".into())
                                        },
                                        "启用"
                                    }
                                    button {
                                        class: "ghost",
                                        disabled: busy() || definition.status == "disabled",
                                        onclick: {
                                            let id = definition.id.clone();
                                            move |_| set_status(id.clone(), "disabled".into())
                                        },
                                        "停用"
                                    }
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
                        let Ok(goods_id) = Uuid::parse_str(&value_goods_id()) else {
                            error.set(Some("商品 ID 格式无效".into()));
                            return;
                        };
                        let Ok(definition_id) = Uuid::parse_str(&value_definition_id()) else {
                            error.set(Some("属性定义 ID 格式无效".into()));
                            return;
                        };
                        let goods_for_values = goods_id;
                        let request = SetGoodsAttributeValueRequest {
                            goods_id: goods_id.to_string(),
                            definition_id: definition_id.to_string(),
                            value: value_input(),
                        };
                        busy.set(true);
                        error.set(None);
                        spawn(async move {
                            match ApiClient::new().set_goods_attribute_value(request).await {
                                Ok(_) => {
                                    match ApiClient::new().goods_attribute_values(goods_for_values).await {
                                        Ok(items) => values.set(items),
                                        Err(message) => error.set(Some(message)),
                                    }
                                    on_notice.call("商品属性值已保存".into());
                                }
                                Err(message) => error.set(Some(message)),
                            }
                            busy.set(false);
                        });
                    },
                    h4 { "商品属性值" }
                    label { "商品 ID"
                        input { value: "{value_goods_id}", oninput: move |event| value_goods_id.set(event.value()) }
                    }
                    label { "属性定义 ID"
                        input { value: "{value_definition_id}", oninput: move |event| value_definition_id.set(event.value()) }
                    }
                    label { "属性值"
                        input { value: "{value_input}", oninput: move |event| value_input.set(event.value()) }
                    }
                    div { class: "form-actions",
                        button { class: "primary", disabled: busy(), "保存属性值" }
                    }
                }
            }
            if !values().is_empty() {
                ul {
                    for value in values() {
                        li { key: "{value.id}",
                            "{value.definition_code}（{value.value_type}）: {value.value}"
                        }
                    }
                }
            }
        }
    }
}

fn definition_form_valid(code: &str, name: &str, version: &str, effective_from: &str) -> bool {
    ![code, name, version, effective_from]
        .iter()
        .any(|value| value.trim().is_empty())
}

fn value_type_options() -> [(&'static str, &'static str); 5] {
    [
        ("text", "文本"),
        ("integer", "整数"),
        ("decimal", "十进制"),
        ("boolean", "布尔"),
        ("date", "日期"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definition_form_requires_key_fields() {
        assert!(definition_form_valid("CODE", "名称", "v1", "2026-01-01"));
        assert!(!definition_form_valid("", "名称", "v1", "2026-01-01"));
        assert!(!definition_form_valid("CODE", "名称", "v1", ""));
    }

    #[test]
    fn extension_ui_exposes_all_typed_value_options() {
        let options = value_type_options();
        assert_eq!(options.len(), 5);
        assert!(options.iter().any(|(code, _)| *code == "decimal"));
        assert!(options.iter().any(|(code, _)| *code == "date"));
    }
}
