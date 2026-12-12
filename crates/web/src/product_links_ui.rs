use std::collections::HashMap;

use dioxus::prelude::*;
use jxc_contracts::*;
use uuid::Uuid;

use crate::{api::ApiClient, catalog_ui::ConfirmDialog};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkTab {
    SkuBindings,
    ScalePlu,
}

#[component]
pub fn ProductLinksPage(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let mut tab = use_signal(|| LinkTab::SkuBindings);
    let can_bind =
        user.can_manage_purchase() || user.can_manage_sales() || user.can_manage_inventory();
    rsx! {
        div {
            div { class: "panel-header",
                div {
                    h3 { "商品关联" }
                    span { class: "muted", "维护旧商品与物料/SKU 的对应关系，以及电子秤 PLU；历史单据仍保留原商品快照" }
                }
            }
            div { class: "tabs",
                button { class: if tab() == LinkTab::SkuBindings { "active" } else { "" }, onclick: move |_| tab.set(LinkTab::SkuBindings), "商品—SKU 绑定" }
                button { class: if tab() == LinkTab::ScalePlu { "active" } else { "" }, onclick: move |_| tab.set(LinkTab::ScalePlu), "电子秤 PLU" }
            }
            match tab() {
                LinkTab::SkuBindings => rsx! {
                    BindingPanel { can_bind, on_notice }
                },
                LinkTab::ScalePlu => rsx! {
                    ScalePanel { admin: user.is_admin(), on_notice }
                },
            }
        }
    }
}

#[component]
fn BindingPanel(can_bind: bool, on_notice: EventHandler<String>) -> Element {
    let mut products = use_signal(Vec::<ProductDto>::new);
    let mut skus = use_signal(Vec::<SkuDto>::new);
    let mut goods = use_signal(Vec::<GoodsDto>::new);
    let mut bindings = use_signal(HashMap::<Uuid, Uuid>::new);
    let mut keyword = use_signal(String::new);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let busy_product = use_signal(|| None::<Uuid>);
    let selected_sku = use_signal(HashMap::<Uuid, String>::new);
    let mut revision = use_signal(|| 0_u64);
    let mut product_total = use_signal(|| 0_i64);
    let mut product_generation = use_signal(|| 0_u64);

    use_effect(move || {
        let _ = revision();
        let search = keyword();
        let generation = *product_generation.peek() + 1;
        product_generation.set(generation);
        loading.set(true);
        spawn(async move {
            let result = ApiClient::new().products(search.trim()).await;
            if *product_generation.peek() == generation {
                match result {
                    Ok(page) => {
                        product_total.set(page.total);
                        products.set(page.items);
                    }
                    Err(message) => error.set(Some(message)),
                }
                loading.set(false);
            }
        });
    });

    use_effect(move || {
        let _ = revision();
        spawn(async move {
            let api = ApiClient::new();
            if let Ok(items) = api.skus().await {
                skus.set(items);
            }
            if let Ok(items) = api.goods().await {
                goods.set(items);
            }
            match api.product_sku_bindings().await {
                Ok(items) => {
                    bindings.set(
                        items
                            .into_iter()
                            .map(|item| (item.product_id, item.sku_id))
                            .collect(),
                    );
                }
                Err(message) => error.set(Some(message)),
            }
        });
    });

    let goods_names: HashMap<Uuid, String> = goods()
        .iter()
        .map(|item| (item.id, format!("{} · {}", item.goods_code, item.name)))
        .collect();
    let sku_rows = skus();
    let filtered = products();

    rsx! {
        div { class: "master-toolbar",
            input {
                placeholder: "搜索商品编码或名称",
                value: "{keyword}",
                oninput: move |event| keyword.set(event.value()),
            }
            button { class: "secondary", onclick: move |_| revision.set(revision() + 1), "刷新" }
        }
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        p { class: "muted", "找到 {product_total()} 个商品；单次最多显示 100 个，结果较多时请补充关键词。" }
        p { class: "muted", "“生成默认物料”会以旧商品编码创建物料和换算率 1 的默认 SKU，并迁移商品图片；编码已被占用时不会自动合并，可改为选择已有 SKU。" }
        div { class: "table-wrap", table { class: "data-table",
            thead { tr { th { "旧商品" } th { "当前绑定" } th { "绑定已有 SKU" } th { "操作" } } }
            tbody {
                if loading() {
                    tr { td { colspan: "4", class: "muted", "正在加载商品与 SKU…" } }
                } else if filtered.is_empty() {
                    tr { td { colspan: "4", class: "muted", "没有匹配的商品" } }
                }
                for product in filtered {
                    BindingRow {
                        key: "{product.id}",
                        product: product.clone(),
                        skus: sku_rows.clone(),
                        goods_names: goods_names.clone(),
                        current_sku: bindings().get(&product.id).copied(),
                        can_bind,
                        busy: busy_product() == Some(product.id),
                        bindings,
                        selected_sku,
                        error,
                        busy_product,
                        revision,
                        on_notice,
                    }
                }
            }
        } }
    }
}

#[component]
fn BindingRow(
    product: ProductDto,
    skus: Vec<SkuDto>,
    goods_names: HashMap<Uuid, String>,
    current_sku: Option<Uuid>,
    can_bind: bool,
    busy: bool,
    mut bindings: Signal<HashMap<Uuid, Uuid>>,
    mut selected_sku: Signal<HashMap<Uuid, String>>,
    mut error: Signal<Option<String>>,
    mut busy_product: Signal<Option<Uuid>>,
    mut revision: Signal<u64>,
    on_notice: EventHandler<String>,
) -> Element {
    let product_id = product.id;
    let current_label = current_sku
        .and_then(|id| skus.iter().find(|sku| sku.id == id))
        .map(|sku| {
            let goods_id = sku.goods_id;
            let goods_name = goods_names
                .get(&goods_id)
                .cloned()
                .unwrap_or_else(|| goods_id.to_string());
            format!("{} · {}", sku.sku_code, goods_name)
        })
        .unwrap_or_else(|| "未绑定（继续使用旧 product_id）".into());
    let selected = selected_sku().get(&product_id).cloned().unwrap_or_default();
    rsx! {
        tr {
            td { strong { "{product.sku}" } div { class: "muted", "{product.name}" } }
            td { "{current_label}" }
            td {
                select {
                    value: "{selected}",
                    disabled: !can_bind || busy,
                    onchange: move |event| {
                        let mut next = selected_sku();
                        next.insert(product_id, event.value());
                        selected_sku.set(next);
                    },
                    option { value: "", "选择 SKU…" }
                    for sku in skus.iter().filter(|sku| sku.active) {
                        option { key: "{sku.id}", value: "{sku.id}", "{sku.sku_code} · {sku.unit_name}" }
                    }
                }
            }
            td { div { class: "actions",
                button {
                    class: "primary",
                    disabled: !can_bind || busy,
                    onclick: move |_| {
                        let chosen = selected_sku().get(&product_id).cloned().unwrap_or_default();
                        let Some(sku_id) = optional_uuid(&chosen) else {
                            error.set(Some("请先选择要绑定的 SKU".into()));
                            return;
                        };
                        busy_product.set(Some(product_id));
                        error.set(None);
                        spawn(async move {
                            let result = ApiClient::new().bind_product_sku(BindProductSkuRequest { product_id, sku_id }).await;
                            finish_binding(result, product_id, &mut bindings, &mut error, &mut busy_product, &mut revision, on_notice);
                        });
                    },
                    if busy { "处理中…" } else { "绑定/改绑" }
                }
                button {
                    class: "secondary",
                    disabled: !can_bind || busy || current_sku.is_some(),
                    title: if current_sku.is_some() { "已绑定商品请使用选择已有 SKU 改绑" } else { "创建默认物料与 SKU 并绑定" },
                    onclick: move |_| {
                        busy_product.set(Some(product_id));
                        error.set(None);
                        spawn(async move {
                            let result = ApiClient::new().ensure_default_product_sku(product_id).await;
                            finish_binding(result, product_id, &mut bindings, &mut error, &mut busy_product, &mut revision, on_notice);
                        });
                    },
                    "生成默认物料"
                }
            } }
        }
    }
}

fn finish_binding(
    result: Result<ProductSkuBindingDto, String>,
    product_id: Uuid,
    bindings: &mut Signal<HashMap<Uuid, Uuid>>,
    error: &mut Signal<Option<String>>,
    busy_product: &mut Signal<Option<Uuid>>,
    revision: &mut Signal<u64>,
    on_notice: EventHandler<String>,
) {
    match result {
        Ok(binding) => {
            let mut next = bindings();
            next.insert(product_id, binding.sku_id);
            bindings.set(next);
            revision.set(revision() + 1);
            on_notice.call("商品与 SKU 关联已保存".into());
        }
        Err(message) => error.set(Some(message)),
    }
    busy_product.set(None);
}

#[component]
fn ScalePanel(admin: bool, on_notice: EventHandler<String>) -> Element {
    let mut products = use_signal(Vec::<ProductDto>::new);
    let mut devices = use_signal(Vec::<ScaleDeviceDto>::new);
    let mut product_keyword = use_signal(String::new);
    let mut product_total = use_signal(|| 0_i64);
    let mut product_generation = use_signal(|| 0_u64);
    let mut selected_product = use_signal(String::new);
    let mut codes = use_signal(Vec::<ProductScaleCodeDto>::new);
    let mut loading = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut show_device = use_signal(|| false);
    let mut editing_device = use_signal(|| None::<ScaleDeviceDto>);
    let mut editing_code = use_signal(|| None::<ProductScaleCodeDto>);
    let mut deleting_device = use_signal(|| None::<ScaleDeviceDto>);
    let mut deleting_code = use_signal(|| None::<ProductScaleCodeDto>);
    let mut delete_busy = use_signal(|| false);
    let mut show_code_form = use_signal(|| false);
    let mut revision = use_signal(|| 0_u64);
    let mut plu_request_generation = use_signal(|| 0_u64);
    let product_id = optional_uuid(&selected_product());

    use_effect(move || {
        let _ = revision();
        spawn(async move {
            if let Ok(items) = ApiClient::new().scale_devices().await {
                devices.set(items);
            }
        });
    });

    use_effect(move || {
        let search = product_keyword();
        let generation = *product_generation.peek() + 1;
        product_generation.set(generation);
        spawn(async move {
            if let Ok(page) = ApiClient::new().products(search.trim()).await {
                if *product_generation.peek() == generation {
                    product_total.set(page.total);
                    products.set(page.items);
                }
            }
        });
    });

    use_effect(move || {
        let _ = revision();
        // 在 effect 内订阅商品切换；generation 只用 peek 读写，避免写信号触发自身重跑。
        let product_id = optional_uuid(&selected_product());
        let generation = *plu_request_generation.peek() + 1;
        plu_request_generation.set(generation);
        codes.set(Vec::new());
        if let Some(id) = product_id {
            loading.set(true);
            spawn(async move {
                let result = ApiClient::new().product_scale_codes(id).await;
                // 快速切换商品或刷新时，只允许最后一次请求写回列表。
                if *plu_request_generation.peek() != generation {
                    return;
                }
                match result {
                    Ok(items) => codes.set(items),
                    Err(message) => error.set(Some(message)),
                }
                loading.set(false);
            });
        } else {
            loading.set(false);
        }
    });

    rsx! {
        div { class: "master-toolbar",
            input {
                placeholder: "搜索商品后选择（最多 100 条）",
                value: "{product_keyword}",
                oninput: move |event| {
                    product_keyword.set(event.value());
                    selected_product.set(String::new());
                },
            }
            select {
                value: "{selected_product}",
                onchange: move |event| {
                    selected_product.set(event.value());
                    editing_code.set(None);
                    show_code_form.set(false);
                },
                option { value: "", "选择旧商品以维护 PLU" }
                for product in products().iter() {
                    option { value: "{product.id}", "{product.sku} · {product.name}" }
                }
            }
            if admin {
                button { class: "secondary", onclick: move |_| { editing_device.set(None); show_device.set(true); }, "新增电子秤" }
            }
        }
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        p { class: "muted", "商品搜索到 {product_total()} 条；结果较多时请输入更具体的编码或名称。" }
        if !admin { p { class: "muted", "电子秤设备与 PLU 维护仅管理员可用，当前为只读视图。" } }
        if !devices().is_empty() {
            div { class: "table-wrap", table { class: "data-table",
                thead { tr { th { "设备" } th { "前缀" } th { "PLU 位数" } th { "数值规则" } th { "状态" } th { "操作" } } }
                tbody { for device in devices() {
                    tr { key: "{device.id}",
                        td { strong { "{device.code}" } div { class: "muted", "{device.name}" } }
                        td { "{device.barcode_prefix}" }
                        td { "{device.plu_length}" }
                        td { "{device.value_kind} / {device.value_digits} 位 / {device.value_decimal_places} 位小数" }
                        td { if device.active { "启用" } else { "停用" } }
                        td { if admin { div { class: "actions",
                            button { class: "ghost", onclick: { let value = device.clone(); move |_| { editing_device.set(Some(value.clone())); show_device.set(true); } }, "编辑" }
                            button { class: "danger", onclick: move |_| deleting_device.set(Some(device.clone())), "删除" }
                        } } }
                    }
                } }
            } }
        }
        if let Some(product_id) = product_id {
            div { class: "panel-header",
                h4 { "商品 PLU" }
                if admin { button { class: "primary", onclick: move |_| { editing_code.set(None); show_code_form.set(true); }, "新增 PLU" } }
            }
            div { class: "table-wrap", table { class: "data-table",
                thead { tr { th { "电子秤" } th { "PLU" } th { "SKU 关联" } th { "状态" } th { "操作" } } }
                tbody {
                    if loading() { tr { td { colspan: "5", class: "muted", "加载中…" } } }
                    for code in codes() {
                        tr { key: "{code.id}",
                            td { "{code.device_code} · {code.device_name}" }
                            td { strong { "{code.plu}" } }
                            td { class: "muted", {code.sku_id.map(|id| id.to_string()).unwrap_or_else(|| "未绑定".into())} }
                            td { if code.active { "启用" } else { "停用" } }
                            td { if admin { div { class: "actions",
                                button { class: "ghost", onclick: { let value = code.clone(); move |_| { editing_code.set(Some(value.clone())); show_code_form.set(true); } }, "编辑" }
                                button { class: "danger", onclick: { let value = code.clone(); move |_| deleting_code.set(Some(value.clone())) }, "删除" }
                            } } }
                        }
                    }
                }
            } }
            if show_code_form() && admin {
                CodeEditor {
                    product_id,
                    value: editing_code(),
                    devices: devices(),
                    on_close: move |_| show_code_form.set(false),
                    on_saved: move |message| {
                        show_code_form.set(false);
                        revision.set(revision() + 1);
                        on_notice.call(message);
                    },
                }
            }
        } else {
            p { class: "muted", "选择商品后查看 PLU。新增 PLU 前请先建立电子秤设备。" }
        }
        if let Some(device) = deleting_device() {
            ConfirmDialog {
                title: "删除电子秤".to_string(),
                message: format!("删除 {} 后，其全部 PLU 映射也会删除。确认继续吗？", device.code),
                confirm_label: "删除设备".to_string(),
                busy: delete_busy(),
                error: error(),
                on_cancel: move |_| deleting_device.set(None),
                on_confirm: move |_| {
                    if delete_busy() { return; }
                    delete_busy.set(true);
                    error.set(None);
                    spawn(async move {
                        match ApiClient::new().delete_scale_device(device.id).await {
                            Ok(()) => {
                                deleting_device.set(None);
                                revision.set(revision() + 1);
                                on_notice.call("电子秤已删除".into());
                            }
                            Err(message) => error.set(Some(message)),
                        }
                        delete_busy.set(false);
                    });
                },
            }
        }
        if let (Some(product_id), Some(code)) = (product_id, deleting_code()) {
            ConfirmDialog {
                title: "删除 PLU".to_string(),
                message: format!("确认删除电子秤 {} 的 PLU {} 吗？", code.device_code, code.plu),
                confirm_label: "删除 PLU".to_string(),
                busy: delete_busy(),
                error: error(),
                on_cancel: move |_| deleting_code.set(None),
                on_confirm: move |_| {
                    if delete_busy() { return; }
                    delete_busy.set(true);
                    error.set(None);
                    spawn(async move {
                        match ApiClient::new().delete_product_scale_code(product_id, code.id).await {
                            Ok(()) => {
                                deleting_code.set(None);
                                revision.set(revision() + 1);
                                on_notice.call("PLU 已删除".into());
                            }
                            Err(message) => error.set(Some(message)),
                        }
                        delete_busy.set(false);
                    });
                },
            }
        }
        if show_device() && admin {
            DeviceEditor {
                value: editing_device(),
                on_close: move |_| show_device.set(false),
                on_saved: move |message| {
                    show_device.set(false);
                    revision.set(revision() + 1);
                    on_notice.call(message);
                },
            }
        }
    }
}

#[component]
fn DeviceEditor(
    value: Option<ScaleDeviceDto>,
    on_close: EventHandler<()>,
    on_saved: EventHandler<String>,
) -> Element {
    let id = value.as_ref().map(|item| item.id);
    let warehouse_id = value.as_ref().and_then(|item| item.warehouse_id);
    let mut code = use_signal(|| {
        value
            .as_ref()
            .map(|item| item.code.clone())
            .unwrap_or_default()
    });
    let mut name = use_signal(|| {
        value
            .as_ref()
            .map(|item| item.name.clone())
            .unwrap_or_default()
    });
    let mut prefix = use_signal(|| {
        value
            .as_ref()
            .map(|item| item.barcode_prefix.clone())
            .unwrap_or_default()
    });
    let mut plu_length = use_signal(|| {
        value
            .as_ref()
            .map(|item| item.plu_length)
            .unwrap_or(5)
            .to_string()
    });
    let mut value_kind = use_signal(|| {
        value
            .as_ref()
            .map(|item| item.value_kind.clone())
            .unwrap_or_else(|| "weight".into())
    });
    let mut value_digits = use_signal(|| {
        value
            .as_ref()
            .map(|item| item.value_digits)
            .unwrap_or(5)
            .to_string()
    });
    let mut decimal_places = use_signal(|| {
        value
            .as_ref()
            .map(|item| item.value_decimal_places)
            .unwrap_or(3)
            .to_string()
    });
    let mut check_digit =
        use_signal(|| value.as_ref().map(|item| item.check_digit).unwrap_or(false));
    let mut active = use_signal(|| value.as_ref().map(|item| item.active).unwrap_or(true));
    let mut error = use_signal(|| None::<String>);
    rsx! {
        form { class: "form-panel", onsubmit: move |event| {
            event.prevent_default();
            let parse_u8 = |value: String, label: &str| value.parse::<u8>().map_err(|_| format!("{label}必须是整数"));
            let plu_length = match parse_u8(plu_length(), "PLU 位数") { Ok(v) => v, Err(message) => { error.set(Some(message)); return; } };
            let value_digits = match parse_u8(value_digits(), "数值位数") { Ok(v) => v, Err(message) => { error.set(Some(message)); return; } };
            let value_decimal_places = match parse_u8(decimal_places(), "小数位") { Ok(v) => v, Err(message) => { error.set(Some(message)); return; } };
            spawn(async move {
                let client = ApiClient::new();
                let result = if let Some(id) = id {
                    client.update_scale_device(id, UpdateScaleDeviceRequest {
                        warehouse_id, code: code(), name: name(), barcode_prefix: prefix(),
                        plu_length, value_kind: value_kind(), value_digits, value_decimal_places,
                        check_digit: check_digit(), active: active(),
                    }).await.map(|_| ())
                } else {
                    client.create_scale_device(CreateScaleDeviceRequest {
                        warehouse_id, code: code(), name: name(), barcode_prefix: prefix(),
                        plu_length, value_kind: value_kind(), value_digits, value_decimal_places,
                        check_digit: check_digit(),
                    }).await.map(|_| ())
                };
                match result {
                    Ok(()) => on_saved.call("电子秤设备已保存".into()),
                    Err(message) => error.set(Some(message)),
                }
            });
        } }
        div { class: "form-header", h4 { if id.is_some() { "编辑电子秤" } else { "新增电子秤" } } button { r#type: "button", class: "close-btn", onclick: move |_| on_close.call(()), "关闭" } }
        div { class: "form-grid",
            label { "设备编码" input { value: "{code}", oninput: move |event| code.set(event.value()) } }
            label { "设备名称" input { value: "{name}", oninput: move |event| name.set(event.value()) } }
            label { "条码前缀（数字，可空）" input { value: "{prefix}", oninput: move |event| prefix.set(event.value()) } }
            label { "PLU 位数（1-8）" input { r#type: "number", min: "1", max: "8", value: "{plu_length}", oninput: move |event| plu_length.set(event.value()) } }
            label { "数值类型" select { value: "{value_kind}", onchange: move |event| value_kind.set(event.value()), option { value: "weight", "重量" } option { value: "price", "金额" } } }
            label { "数值位数（1-8）" input { r#type: "number", min: "1", max: "8", value: "{value_digits}", oninput: move |event| value_digits.set(event.value()) } }
            label { "小数位（0-3）" input { r#type: "number", min: "0", max: "3", value: "{decimal_places}", oninput: move |event| decimal_places.set(event.value()) } }
            label { class: "check-line", input { r#type: "checkbox", checked: check_digit(), onchange: move |event| check_digit.set(event.checked()) } "末位为校验位" }
            if id.is_some() { label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用" } }
        }
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        div { class: "form-actions", button { class: "primary", "保存设备" } }
    }
}

#[component]
fn CodeEditor(
    product_id: Uuid,
    value: Option<ProductScaleCodeDto>,
    devices: Vec<ScaleDeviceDto>,
    on_close: EventHandler<()>,
    on_saved: EventHandler<String>,
) -> Element {
    let code_id = value.as_ref().map(|item| item.id);
    let mut device_id = use_signal(|| {
        value
            .as_ref()
            .map(|item| item.scale_device_id.to_string())
            .unwrap_or_default()
    });
    let mut plu = use_signal(|| {
        value
            .as_ref()
            .map(|item| item.plu.clone())
            .unwrap_or_default()
    });
    let mut active = use_signal(|| value.as_ref().map(|item| item.active).unwrap_or(true));
    let mut error = use_signal(|| None::<String>);
    rsx! {
        form { class: "form-panel", onsubmit: move |event| {
            event.prevent_default();
            let Some(device) = optional_uuid(&device_id()) else { error.set(Some("请选择电子秤".into())); return; };
            let plu = plu();
            spawn(async move {
                let client = ApiClient::new();
                let result = if let Some(code_id) = code_id {
                    client.update_product_scale_code(product_id, code_id, UpdateProductScaleCodeRequest { plu, active: active() }).await.map(|_| ())
                } else {
                    client.create_product_scale_code(product_id, CreateProductScaleCodeRequest { scale_device_id: device, plu }).await.map(|_| ())
                };
                match result {
                    Ok(()) => on_saved.call("PLU 已保存".into()),
                    Err(message) => error.set(Some(message)),
                }
            });
        } }
        div { class: "form-header", h4 { if code_id.is_some() { "编辑 PLU" } else { "新增 PLU" } } button { r#type: "button", class: "close-btn", onclick: move |_| on_close.call(()), "关闭" } }
        div { class: "form-grid",
            label { "电子秤" select { disabled: code_id.is_some(), value: "{device_id}", onchange: move |event| device_id.set(event.value()), option { value: "", "请选择设备" } for device in devices.iter().filter(|item| item.active) { option { value: "{device.id}", "{device.code} · {device.name}" } } } }
            label { "PLU" input { value: "{plu}", oninput: move |event| plu.set(event.value()) } }
            if code_id.is_some() { label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用" } }
        }
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        div { class: "form-actions", button { class: "primary", "保存 PLU" } }
    }
}

fn optional_uuid(value: &str) -> Option<Uuid> {
    let value = value.trim();
    if value.is_empty() {
        None
    } else {
        Uuid::parse_str(value).ok()
    }
}
