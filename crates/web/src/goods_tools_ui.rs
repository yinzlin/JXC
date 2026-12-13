use dioxus::prelude::*;
use jxc_contracts::*;
use uuid::Uuid;

use crate::{api::ApiClient, catalog_ui::ConfirmDialog, layout::Pagination};

const MAPPING_PAGE_LIMIT: i64 = 25;

#[component]
pub fn ScanPanel(user: CurrentUser) -> Element {
    let can_write =
        user.can_manage_purchase() || user.can_manage_sales() || user.can_manage_inventory();
    let mut code = use_signal(String::new);
    let mut devices = use_signal(Vec::<ScaleDeviceDto>::new);
    let mut device_id = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut result = use_signal(|| None::<SkuScanResultDto>);

    use_effect(move || {
        spawn(async move {
            if let Ok(items) = ApiClient::new().scale_devices().await {
                devices.set(items.into_iter().filter(|item| item.active).collect());
            }
        });
    });

    let mut do_scan = move || {
        let raw = code().trim().to_string();
        if raw.is_empty() || busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        result.set(None);
        let selected_device = Uuid::parse_str(&device_id()).ok();
        spawn(async move {
            match ApiClient::new()
                .scan_sku(SkuScanRequest {
                    code: raw,
                    device_id: selected_device,
                })
                .await
            {
                Ok(value) => result.set(Some(value)),
                Err(message) => error.set(Some(message)),
            }
            busy.set(false);
        });
    };
    let scan = move |_: Event<MouseData>| do_scan();

    rsx! {
        div { class: "scan-panel",
            div { class: "panel scan-card",
                h3 { "扫码解析" }
                p { class: "muted", "支持 SKU 自身条码/编码、已绑定旧商品的有效条码与商品编码；选择电子秤设备后可解析称码 PLU 和称重值。" }
                div { class: "scan-input-row",
                    input {
                        placeholder: "扫描或输入条码 / SKU / 商品编码",
                        value: "{code}",
                        autofocus: true,
                        oninput: move |event| code.set(event.value()),
                        onkeydown: move |event| {
                            if event.key() == Key::Enter {
                                do_scan();
                            }
                        },
                    }
                    select {
                        value: "{device_id}",
                        onchange: move |event| device_id.set(event.value()),
                        option { value: "", "普通条码 / 编码" }
                        for device in devices() {
                            option { value: "{device.id}", "电子秤：{device.name}（{device.code}）" }
                        }
                    }
                    button { class: "primary", disabled: busy(), onclick: scan, if busy() { "解析中…" } else { "解析" } }
                }
                if let Some(message) = error() { div { class: "alert error", "{message}" } }
                if let Some(value) = result() {
                    ScanResult { value, can_write }
                }
            }
        }
    }
}

#[component]
fn ScanResult(value: SkuScanResultDto, can_write: bool) -> Element {
    let status_class = match value.status.as_str() {
        "resolved" => "tag green",
        "ambiguous" | "unbound" => "tag amber",
        _ => "tag",
    };
    let candidate_count = value.candidates.len();
    rsx! {
        div { class: "scan-result",
            p { span { class: "{status_class}", "{value.status}" } " {value.message}" }
            if value.scale_plu.is_some() {
                p { class: "muted",
                    "PLU：{value.scale_plu.clone().unwrap_or_default()} · 值类型：{value.scale_value_kind.clone().unwrap_or_default()} · 解析值：{value.scale_value.clone().unwrap_or_default()}"
                }
            }
            if value.status == "unbound" {
                p { class: "alert warning",
                    "旧商品 {value.unbound_product_code.clone().unwrap_or_default()} 尚未绑定 SKU。请由有商品关联权限的用户到“商品关联”页完成绑定。"
                }
            }
            if !value.candidates.is_empty() {
                div { class: "table-wrap", table { class: "data-table",
                    thead { tr { th { "物料" } th { "SKU" } th { "包装/单位" } th { "换算率" } th { "命中依据" } } }
                    tbody {
                        for item in value.candidates.clone() {
                            tr { key: "{item.sku.id}",
                                td { strong { "{item.goods.goods_code}" } div { class: "muted", "{item.goods.name}" } }
                                td { "{item.sku.sku_code}" }
                                td { "{item.sku.package_spec.clone().unwrap_or_default()}" div { class: "muted", "{item.sku.unit_name}" } }
                                td { "{item.sku.conversion_rate}" }
                                td { "{item.matched_by.join(\", \")}" }
                            }
                        }
                    }
                } }
                if candidate_count > 1 && can_write {
                    p { class: "muted", "多候选时不自动选择；请根据物料、包装和换算率人工确认后再开单。" }
                }
            }
        }
    }
}

#[component]
pub fn ExternalMappingsPanel(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let admin = user.is_admin();
    let mut entity_type = use_signal(|| "sku".to_string());
    let mut source_system = use_signal(String::new);
    let mut offset = use_signal(|| 0_i64);
    let mut page = use_signal(|| empty_mapping_page());
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut revision = use_signal(|| 0_u64);
    let mut request_generation = use_signal(|| 0_u64);
    let mut binding = use_signal(|| false);
    let mut unbind_target = use_signal(|| None::<ExternalMappingDto>);

    use_effect(move || {
        let _ = revision();
        let kind = entity_type();
        let system = source_system();
        let current_offset = offset();
        let generation = *request_generation.peek() + 1;
        request_generation.set(generation);
        loading.set(true);
        spawn(async move {
            let result = ApiClient::new()
                .external_mappings(
                    Some(&kind),
                    Some(&system),
                    None,
                    MAPPING_PAGE_LIMIT,
                    current_offset,
                )
                .await;
            if *request_generation.peek() != generation {
                return;
            }
            match result {
                Ok(value) => page.set(value),
                Err(message) => error.set(Some(message)),
            }
            loading.set(false);
        });
    });

    let mut refresh = move || revision.set(revision() + 1);
    let on_bound = move |message: String| {
        binding.set(false);
        refresh();
        on_notice.call(message);
    };

    rsx! {
        div {
            div { class: "panel-header",
                div {
                    h3 { "外部编码映射" }
                    span { class: "muted", "来源系统 + 来源编码 + 实体类型在租户内唯一；同一目标可保留多个外部编码。" }
                }
                if admin {
                    button { class: "primary", onclick: move |_| binding.set(true), "手工绑定" }
                }
            }
            div { class: "master-toolbar",
                select {
                    value: "{entity_type}",
                    onchange: move |event| { entity_type.set(event.value()); offset.set(0); },
                    option { value: "sku", "SKU" }
                    option { value: "goods", "物料" }
                    option { value: "partner", "往来单位" }
                    option { value: "warehouse", "仓库" }
                }
                input {
                    placeholder: "按来源系统筛选，如 shopify / supplier-a",
                    value: "{source_system}",
                    oninput: move |event| { source_system.set(event.value()); offset.set(0); },
                }
                button { class: "secondary", onclick: move |_| refresh(), "刷新" }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "table-wrap", table { class: "data-table",
                thead { tr { th { "来源系统" } th { "来源编码" } th { "实体类型" } th { "目标 ID" } th { "匹配方式" } th { "置信度" } th { "操作" } } }
                tbody {
                    if loading() {
                        tr { td { colspan: "7", class: "muted", "正在加载外部映射…" } }
                    } else if page().items.is_empty() {
                        tr { td { colspan: "7", class: "muted", "没有匹配的外部编码；可由管理员手工绑定。" } }
                    }
                    for item in page().items {
                        tr { key: "{item.id}",
                            td { strong { "{item.source_system}" } }
                            td { "{item.source_code}" }
                            td { "{entity_label(&item.entity_type)}" }
                            td { code { "{item.target_id}" } }
                            td { "{match_label(&item.match_type)}" }
                            td { "{item.confidence}" }
                            td {
                                if admin {
                                    button {
                                        class: "link-button danger-text",
                                        onclick: {
                                            let value = item.clone();
                                            move |_| unbind_target.set(Some(value.clone()))
                                        },
                                        "解绑"
                                    }
                                }
                            }
                        }
                    }
                }
            } }
            Pagination {
                total: page().total,
                offset: page().offset,
                limit: page().limit.max(1),
                on_change: move |next| offset.set(next),
            }
        }
        if binding() {
            BindMappingDialog {
                initial_entity_type: entity_type(),
                on_close: move |_| binding.set(false),
                on_saved: on_bound,
            }
        }
        if let Some(item) = unbind_target() {
            UnbindDialog {
                item,
                on_close: move |_| unbind_target.set(None),
                on_done: move |message| {
                    unbind_target.set(None);
                    refresh();
                    on_notice.call(message);
                },
            }
        }
    }
}

#[component]
fn BindMappingDialog(
    initial_entity_type: String,
    on_close: EventHandler<()>,
    on_saved: EventHandler<String>,
) -> Element {
    let mut entity_type = use_signal(|| initial_entity_type);
    let mut source_system = use_signal(String::new);
    let mut source_code = use_signal(String::new);
    let mut target_id = use_signal(String::new);
    let mut skus = use_signal(Vec::<SkuDto>::new);
    let mut goods = use_signal(Vec::<GoodsDto>::new);
    let mut partners = use_signal(Vec::<PartnerDto>::new);
    let mut warehouses = use_signal(Vec::<WarehouseDto>::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    use_effect(move || {
        spawn(async move {
            let api = ApiClient::new();
            if let Ok(items) = api.skus().await {
                skus.set(items);
            }
            if let Ok(items) = api.goods().await {
                goods.set(items);
            }
            if let Ok(page) = api.partners("").await {
                partners.set(page.items);
            }
            if let Ok(page) = api.warehouses("").await {
                warehouses.set(page.items);
            }
        });
    });

    let submit = move |event: Event<FormData>| {
        event.prevent_default();
        if busy() {
            return;
        }
        let Some(target) = Uuid::parse_str(target_id().trim()).ok() else {
            error.set(Some("请选择有效的目标记录".into()));
            return;
        };
        if source_system().trim().is_empty() || source_code().trim().is_empty() {
            error.set(Some("来源系统和来源编码不能为空".into()));
            return;
        }
        busy.set(true);
        error.set(None);
        let request = BindExternalMappingRequest {
            entity_type: entity_type(),
            source_system: source_system(),
            source_code: source_code(),
            target_id: target,
            match_type: None,
            confidence: None,
        };
        spawn(async move {
            match ApiClient::new().bind_external_mapping(request).await {
                Ok(_) => on_saved("外部编码已绑定".into()),
                Err(message) => {
                    error.set(Some(message));
                    busy.set(false);
                }
            }
        });
    };

    rsx! {
        div { class: "modal-backdrop", role: "dialog", aria_modal: "true", aria_label: "手工绑定外部编码",
            section { class: "panel category-editor mapping-editor",
                div { class: "form-header",
                    h3 { "手工绑定外部编码" }
                    button { class: "close-btn", onclick: move |_| on_close.call(()), "关闭" }
                }
                form { onsubmit: submit,
                    div { class: "form-grid",
                        label { class: "form-field", span { "实体类型" }
                            select {
                                value: "{entity_type}",
                                onchange: move |event| { entity_type.set(event.value()); target_id.set(String::new()); },
                                option { value: "sku", "SKU" }
                                option { value: "goods", "物料" }
                                option { value: "partner", "往来单位" }
                                option { value: "warehouse", "仓库" }
                            }
                        }
                        label { class: "form-field", span { "来源系统 *" }
                            input { placeholder: "如 shopify / supplier-a", value: "{source_system}", oninput: move |event| source_system.set(event.value()) }
                        }
                        label { class: "form-field", span { "来源编码 *" }
                            input { value: "{source_code}", oninput: move |event| source_code.set(event.value()) }
                        }
                        label { class: "form-field span-2", span { "映射目标 *" }
                            select { value: "{target_id}", onchange: move |event| target_id.set(event.value()),
                                option { value: "", "请选择目标记录" }
                                match entity_type().as_str() {
                                    "goods" => rsx! { for item in goods() { option { value: "{item.id}", "{item.goods_code} · {item.name}" } } },
                                    "partner" => rsx! { for item in partners() { option { value: "{item.id}", "{item.code} · {item.name}" } } },
                                    "warehouse" => rsx! { for item in warehouses() { option { value: "{item.id}", "{item.code} · {item.name}" } } },
                                    _ => rsx! { for item in skus() { option { value: "{item.id}", "{item.sku_code} · {item.package_spec.clone().unwrap_or_default()}" } } },
                                }
                            }
                        }
                    }
                    p { class: "muted", "手工绑定固定记为 manual / 1.0000。若来源编码已绑定其他目标，后端会拒绝；请先解绑原记录。" }
                    if let Some(message) = error() { div { class: "alert error", "{message}" } }
                    div { class: "form-actions",
                        button { type: "button", class: "secondary", onclick: move |_| on_close.call(()), "取消" }
                        button { class: "primary", r#type: "submit", disabled: busy(), if busy() { "绑定中…" } else { "确认绑定" } }
                    }
                }
            }
        }
    }
}

#[component]
fn UnbindDialog(
    item: ExternalMappingDto,
    on_close: EventHandler<()>,
    on_done: EventHandler<String>,
) -> Element {
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let item_id = item.id;
    let confirm = move |_| {
        if busy() {
            return;
        }
        busy.set(true);
        spawn(async move {
            match ApiClient::new().unbind_external_mapping(item_id).await {
                Ok(()) => on_done("外部编码已解绑".into()),
                Err(message) => error.set(Some(message)),
            }
            busy.set(false);
        });
    };
    rsx! {
        ConfirmDialog {
            title: "解绑外部编码".to_string(),
            message: format!("确认解除 {} : {} 到目标 {} 的映射？解绑后新导入将重新匹配，历史单据不受影响。", item.source_system, item.source_code, item.target_id),
            confirm_label: "确认解绑".to_string(),
            busy: busy(),
            error: error(),
            on_cancel: move |_| on_close.call(()),
            on_confirm: confirm,
        }
    }
}

fn empty_mapping_page() -> Page<ExternalMappingDto> {
    Page {
        items: Vec::new(),
        total: 0,
        limit: MAPPING_PAGE_LIMIT,
        offset: 0,
    }
}

fn entity_label(value: &str) -> &'static str {
    match value {
        "goods" => "物料",
        "sku" => "SKU",
        "partner" => "往来单位",
        "warehouse" => "仓库",
        _ => "未知",
    }
}

fn match_label(value: &str) -> &'static str {
    match value {
        "manual" => "人工",
        "strong" => "强匹配",
        "scored" => "评分",
        _ => "未知",
    }
}
