use dioxus::prelude::*;
use jxc_contracts::*;
use uuid::Uuid;

use crate::{
    api::ApiClient,
    catalog_ui::{CategorySelect, ConfirmDialog, ImageUrlField},
    layout::Pagination,
};

const PAGE_LIMIT: i64 = 25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditorMode {
    Simple,
    Standard,
}

#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
enum EditorTarget {
    Create(EditorMode),
    Goods(GoodsDto),
}

#[derive(Clone, Debug, PartialEq)]
struct SkuEditorTarget {
    goods_id: Uuid,
    sku: Option<SkuDto>,
}

#[derive(Clone, Debug, PartialEq)]
struct DeactivationTarget {
    kind: &'static str,
    id: Uuid,
    label: String,
    active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GoodsWorkspaceTab {
    Catalog,
    Scan,
    ExternalMappings,
}

#[component]
pub fn GoodsPage(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let mut tab = use_signal(|| GoodsWorkspaceTab::Catalog);
    rsx! {
        div { class: "goods-workspace",
            div { class: "tabs",
                button { class: if tab() == GoodsWorkspaceTab::Catalog { "active" } else { "" }, onclick: move |_| tab.set(GoodsWorkspaceTab::Catalog), "物料目录" }
                button { class: if tab() == GoodsWorkspaceTab::Scan { "active" } else { "" }, onclick: move |_| tab.set(GoodsWorkspaceTab::Scan), "扫码解析" }
                button { class: if tab() == GoodsWorkspaceTab::ExternalMappings { "active" } else { "" }, onclick: move |_| tab.set(GoodsWorkspaceTab::ExternalMappings), "外部编码" }
            }
            match tab() {
                GoodsWorkspaceTab::Catalog => rsx! { GoodsCatalog { user, on_notice } },
                GoodsWorkspaceTab::Scan => rsx! { crate::goods_tools_ui::ScanPanel { user } },
                GoodsWorkspaceTab::ExternalMappings => rsx! { crate::goods_tools_ui::ExternalMappingsPanel { user, on_notice } },
            }
        }
    }
}

#[component]
fn GoodsCatalog(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let can_write =
        user.can_manage_purchase() || user.can_manage_sales() || user.can_manage_inventory();
    let mut keyword = use_signal(String::new);
    let mut active_filter = use_signal(|| "all".to_string());
    let mut offset = use_signal(|| 0_i64);
    let mut page = use_signal(empty_goods_page);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut revision = use_signal(|| 0_u64);
    let mut sku_revision = use_signal(|| 0_u64);
    let mut generation = use_signal(|| 0_u64);
    let mut units = use_signal(Vec::<UnitDto>::new);
    let mut categories = use_signal(Vec::<CategoryDto>::new);
    let mut editor = use_signal(|| None::<EditorTarget>);
    let mut sku_editor = use_signal(|| None::<SkuEditorTarget>);
    let mut deactivation = use_signal(|| None::<DeactivationTarget>);
    let mut merge_source = use_signal(|| None::<GoodsDto>);

    use_effect(move || {
        let _ = revision();
        let search = keyword();
        let active = match active_filter().as_str() {
            "active" => Some(true),
            "inactive" => Some(false),
            _ => None,
        };
        let current_offset = offset();
        let request_generation = *generation.peek() + 1;
        generation.set(request_generation);
        loading.set(true);
        spawn(async move {
            let result = ApiClient::new()
                .goods_page(search.trim(), active, PAGE_LIMIT, current_offset)
                .await;
            if *generation.peek() != request_generation {
                return;
            }
            match result {
                Ok(value) => page.set(value),
                Err(message) => error.set(Some(message)),
            }
            loading.set(false);
        });
    });

    use_effect(move || {
        spawn(async move {
            let api = ApiClient::new();
            if let Ok(items) = api.units().await {
                units.set(items);
            }
            if let Ok(items) = api.categories("product").await {
                categories.set(items);
            }
        });
    });

    let mut refresh = move || {
        revision.set(revision() + 1);
    };
    let mut open_create = move |mode| {
        error.set(None);
        editor.set(Some(EditorTarget::Create(mode)));
    };

    rsx! {
        div {
            class: "panel-header",
            div {
                h3 { "物料与 SKU" }
                span { class: "muted", "物料承载品名、分类和管理开关；SKU 承载包装、交易单位、换算率与条码。" }
            }
            if can_write {
                div { class: "actions",
                    button { class: "primary", onclick: move |_| open_create(EditorMode::Simple), "简易新建" }
                    button { class: "secondary", onclick: move |_| open_create(EditorMode::Standard), "标准新建" }
                }
            }
        }

        div { class: "master-toolbar",
            input {
                placeholder: "搜索物料编码、名称或规格",
                value: "{keyword}",
                oninput: move |event| {
                    keyword.set(event.value());
                    offset.set(0);
                },
            }
            select {
                value: "{active_filter}",
                onchange: move |event| {
                    active_filter.set(event.value());
                    offset.set(0);
                },
                option { value: "all", "全部状态" }
                option { value: "active", "仅启用" }
                option { value: "inactive", "仅停用" }
            }
            button { class: "secondary", onclick: move |_| refresh(), "刷新" }
        }

        if let Some(message) = error() {
            div { class: "alert error", "{message}" }
        }

        div { class: "table-wrap",
            table { class: "data-table goods-table",
                thead { tr {
                    th { "物料" }
                    th { "基本规格" }
                    th { "基准单位" }
                    th { "分类" }
                    th { "状态" }
                    th { "SKU" }
                    th { "操作" }
                } }
                tbody {
                    if loading() {
                        tr { td { colspan: "7", class: "muted", "正在加载物料…" } }
                    } else if page().items.is_empty() {
                        tr { td { colspan: "7", class: "muted", "没有匹配的物料，可使用“简易新建”一次创建物料和默认 SKU。" } }
                    }
                    for goods in page().items {
                        GoodsRow {
                            key: "{goods.id}",
                            goods: goods.clone(),
                            categories: categories(),
                            can_write,
                            on_edit: move |value: GoodsDto| {
                                error.set(None);
                                spawn(async move {
                                    match ApiClient::new().goods_detail(value.id).await {
                                        Ok(detail) => editor.set(Some(EditorTarget::Goods(detail))),
                                        Err(message) => error.set(Some(message)),
                                    }
                                });
                            },
                            on_manage_skus: move |goods_id| {
                                sku_editor.set(Some(SkuEditorTarget { goods_id, sku: None }));
                            },
                            on_deactivate: move |target| deactivation.set(Some(target)),
                            on_merge: move |value| merge_source.set(Some(value)),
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

        if let Some(target) = editor() {
            GoodsEditor {
                target,
                units: units(),
                categories: categories(),
                on_close: move |_| editor.set(None),
                on_saved: move |message: String| {
                    editor.set(None);
                    refresh();
                    on_notice.call(message);
                },
            }
        }

        if let Some(target) = sku_editor() {
            SkuManager {
                goods_id: target.goods_id,
                goods: page().items.into_iter().find(|item| item.id == target.goods_id),
                user: user.clone(),
                units: units(),
                can_write,
                revision: sku_revision,
                on_close: move |_| sku_editor.set(None),
                on_notice,
                on_goods_saved: move |saved: GoodsDto| {
                    let mut current = page();
                    if let Some(item) = current.items.iter_mut().find(|item| item.id == saved.id) {
                        *item = saved;
                    }
                    page.set(current);
                },
                on_deactivate: move |value| deactivation.set(Some(value)),
            }
        }

        if let Some(source) = merge_source() {
            MergeGoodsDialog {
                source,
                on_close: move |_| merge_source.set(None),
                on_done: move |message| {
                    merge_source.set(None);
                    refresh();
                    sku_revision.set(sku_revision() + 1);
                    on_notice.call(message);
                },
            }
        }

        if let Some(target) = deactivation() {
            DeactivationDialog {
                target,
                on_close: move |_| deactivation.set(None),
                on_done: move |message| {
                    deactivation.set(None);
                    refresh();
                    sku_revision.set(sku_revision() + 1);
                    on_notice.call(message);
                },
            }
        }
    }
}

#[component]
fn GoodsRow(
    goods: GoodsDto,
    categories: Vec<CategoryDto>,
    can_write: bool,
    on_edit: EventHandler<GoodsDto>,
    on_manage_skus: EventHandler<Uuid>,
    on_deactivate: EventHandler<DeactivationTarget>,
    on_merge: EventHandler<GoodsDto>,
) -> Element {
    let goods_id = goods.id;
    let goods_code = goods.goods_code.clone();
    let goods_name = goods.name.clone();
    let goods_spec = goods.spec_base.clone().unwrap_or_default();
    let goods_unit = goods.base_unit_name.clone();
    let goods_for_edit = goods.clone();
    let goods_for_merge = goods.clone();
    let goods_active = goods.active;
    let merged = goods.merged_to_goods_id.is_some();
    let category = goods
        .category_id
        .and_then(|id| categories.iter().find(|item| item.id == id))
        .map(|item| item.name.clone())
        .unwrap_or_else(|| "未分类".to_string());
    let target = DeactivationTarget {
        kind: "goods",
        id: goods.id,
        label: format!("{} {}", goods_code, goods_name),
        active: goods.active,
    };
    rsx! {
        tr {
            td { strong { "{goods_code}" } div { class: "muted", "{goods_name}" } }
            td { "{goods_spec}" }
            td { "{goods_unit}" }
            td { "{category}" }
            td {
                if merged { span { class: "tag amber", "已合并" } }
                else if goods_active { span { class: "tag green", "启用" } }
                else { span { class: "tag", "停用" } }
            }
            td { button { class: "link-button", onclick: move |_| on_manage_skus.call(goods_id), "管理 SKU" } }
            td { div { class: "actions",
                if can_write && !merged {
                    button { class: "ghost", onclick: move |_| on_edit.call(goods_for_edit.clone()), "编辑" }
                    button {
                        class: if goods_active { "danger" } else { "secondary" },
                        onclick: move |_| on_deactivate.call(target.clone()),
                        if goods_active { "停用" } else { "重新启用" }
                    }
                    button {
                        class: "link-button",
                        onclick: move |_| on_merge.call(goods_for_merge.clone()),
                        "合并"
                    }
                } else if merged {
                    span { class: "muted", "仅保留审计记录" }
                }
            } }
        }
    }
}

#[component]
fn GoodsEditor(
    target: EditorTarget,
    units: Vec<UnitDto>,
    categories: Vec<CategoryDto>,
    on_close: EventHandler<()>,
    on_saved: EventHandler<String>,
) -> Element {
    let editing = matches!(target, EditorTarget::Goods(_));
    let initial = match &target {
        EditorTarget::Create(mode) => GoodsDraft::create(*mode, &units),
        EditorTarget::Goods(goods) => GoodsDraft::from_goods(goods),
    };
    let mut draft = use_signal(|| initial);
    let image = use_signal(|| draft.peek().image.clone());
    use_effect(move || {
        draft.write().image = image();
    });
    let mut saving = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let is_standard = draft().mode == EditorMode::Standard && !editing;

    let save = move |_| {
        if saving() {
            return;
        }
        let value = draft();
        if value.code.trim().is_empty()
            || value.name.trim().is_empty()
            || value.unit_name.trim().is_empty()
        {
            error.set(Some("物料编码、名称和基准单位不能为空".into()));
            return;
        }
        saving.set(true);
        error.set(None);
        let target = target.clone();
        spawn(async move {
            let api = ApiClient::new();
            let result = match target {
                EditorTarget::Create(EditorMode::Simple) => {
                    let request = CreateGoodsWithDefaultSkuRequest {
                        goods: value.create_request(),
                        sku_code: optional_text(value.default_sku_code),
                        barcode: optional_text(value.barcode),
                        package_spec: optional_text(value.package_spec),
                    };
                    api.create_goods_with_default_sku(request)
                        .await
                        .map(|_| "物料和默认 SKU 已创建".to_string())
                }
                EditorTarget::Create(EditorMode::Standard) => api
                    .create_goods(value.create_request())
                    .await
                    .map(|_| "物料已创建，可继续添加多个 SKU".to_string()),
                EditorTarget::Goods(goods) => api
                    .update_goods(goods.id, value.update_request())
                    .await
                    .map(|_| "物料已保存".to_string()),
            };
            match result {
                Ok(message) => on_saved.call(message),
                Err(message) => error.set(Some(message)),
            }
            saving.set(false);
        });
    };

    rsx! {
        div { class: "modal-backdrop", role: "dialog", aria_modal: "true", aria_label: "物料编辑",
            section { class: "panel category-editor goods-editor",
                div { class: "form-header",
                    h3 { if editing { "编辑物料" } else { if draft().mode == EditorMode::Simple { "简易新建物料" } else { "标准新建物料" } } }
                    button { class: "close-btn", disabled: saving(), onclick: move |_| on_close.call(()), "关闭" }
                }
                if !editing {
                    div { class: "tabs",
                        button { class: if draft().mode == EditorMode::Simple { "active" } else { "" }, onclick: move |_| draft.write().mode = EditorMode::Simple, "简易模式：物料 + 默认 SKU" }
                        button { class: if draft().mode == EditorMode::Standard { "active" } else { "" }, onclick: move |_| draft.write().mode = EditorMode::Standard, "标准模式：先建物料，再多规格" }
                    }
                }
                if let Some(message) = error() { div { class: "alert error", "{message}" } }
                div { class: "form-grid",
                    label { class: "form-field", span { "物料编码 *" }
                        input { value: "{draft().code}", disabled: editing, oninput: move |event| draft.write().code = event.value() }
                    }
                    label { class: "form-field", span { "物料名称 *" }
                        input { value: "{draft().name}", oninput: move |event| draft.write().name = event.value() }
                    }
                    label { class: "form-field", span { "基本规格" }
                        input { value: "{draft().spec}", placeholder: "如 30 枚/盒", oninput: move |event| draft.write().spec = event.value() }
                    }
                    label { class: "form-field", span { "分类" }
                        CategorySelect {
                            categories: categories.clone(),
                            value: draft().category_id,
                            on_change: move |value| draft.write().category_id = value,
                        }
                    }
                    label { class: "form-field", span { "基准单位 *" }
                        input {
                            list: "goods-unit-options",
                            value: "{draft().unit_name}",
                            oninput: move |event| {
                                let value = event.value();
                                let unit_id = units.iter().find(|unit| unit.name == value).map(|unit| unit.id.to_string()).unwrap_or_default();
                                let mut current = draft.write();
                                current.unit_name = value;
                                current.unit_id = unit_id;
                            },
                        }
                        datalist { id: "goods-unit-options",
                            for unit in units.iter().filter(|unit| unit.active) { option { value: "{unit.name}" } }
                        }
                    }
                    p { class: "muted span-2", "物料启停请使用列表中的“停用/重新启用”，停用前会检查未审核单据。" }
                    ImageUrlField { value: image }
                    FieldFlags { draft }
                    if draft().mode == EditorMode::Simple && !editing {
                        label { class: "form-field", span { "默认 SKU 编码" }
                            input { value: "{draft().default_sku_code}", placeholder: "留空则与物料编码相同", oninput: move |event| draft.write().default_sku_code = event.value() }
                        }
                        label { class: "form-field", span { "包装规格" }
                            input { value: "{draft().package_spec}", oninput: move |event| draft.write().package_spec = event.value() }
                        }
                        label { class: "form-field", span { "条码" }
                            input { value: "{draft().barcode}", oninput: move |event| draft.write().barcode = event.value() }
                        }
                        p { class: "muted span-2", "默认 SKU 使用基准单位，换算率为 1；创建后可在“管理 SKU”中调整包装单位与换算率。" }
                    }
                }
                if is_standard {
                    p { class: "conversion-preview", "保存物料后，在物料行点击“管理 SKU”添加不同包装、条码和换算率的规格。" }
                }
                div { class: "form-actions",
                    button { class: "ghost", disabled: saving(), onclick: move |_| on_close.call(()), "取消" }
                    button { class: "primary", disabled: saving(), onclick: save, if saving() { "保存中…" } else { "保存" } }
                }
            }
        }
    }
}

#[component]
fn FieldFlags(mut draft: Signal<GoodsDraft>) -> Element {
    let flags = [
        ("purchase_allowed", "允许采购"),
        ("sales_allowed", "允许销售"),
        ("track_inventory", "跟踪库存"),
        ("has_batch", "批次管理"),
        ("has_expire", "效期管理"),
        ("has_serial_number", "序列号管理"),
        ("is_service", "服务类（不跟踪库存）"),
        ("allow_negative_stock", "允许负库存"),
        ("production_consumable", "生产耗用"),
        ("manufactured", "可生产"),
        ("is_bom_root", "BOM 本体"),
    ];
    rsx! {
        fieldset { class: "span-2 goods-flags",
            legend { "业务与库存开关" }
            div { class: "goods-flag-grid",
                for (key, label) in flags {
                    label { class: "check-line",
                        input {
                            r#type: "checkbox",
                            checked: draft().flag(key),
                            onchange: move |event| draft.write().set_flag(key, event.checked()),
                        }
                        "{label}"
                    }
                }
            }
        }
    }
}

#[component]
fn SkuManager(
    goods_id: Uuid,
    goods: Option<GoodsDto>,
    user: CurrentUser,
    units: Vec<UnitDto>,
    can_write: bool,
    revision: Signal<u64>,
    on_close: EventHandler<()>,
    on_notice: EventHandler<String>,
    on_goods_saved: EventHandler<GoodsDto>,
    on_deactivate: EventHandler<DeactivationTarget>,
) -> Element {
    let mut skus = use_signal(Vec::<SkuDto>::new);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut local_revision = use_signal(|| 0_u64);
    let mut load_generation = use_signal(|| 0_u64);
    let mut editor = use_signal(|| None::<SkuEditorTarget>);
    let mut master_sku = use_signal(|| None::<SkuDto>);

    use_effect(move || {
        let _ = revision();
        let _ = local_revision();
        let generation = *load_generation.peek() + 1;
        load_generation.set(generation);
        loading.set(true);
        spawn(async move {
            let result = ApiClient::new().skus_for_goods(goods_id).await;
            if *load_generation.peek() != generation {
                return;
            }
            match result {
                Ok(items) => skus.set(items),
                Err(message) => error.set(Some(message)),
            }
            loading.set(false);
        });
    });

    rsx! {
        div { class: "modal-backdrop", role: "dialog", aria_modal: "true", aria_label: "SKU 管理",
            section { class: "panel category-editor sku-manager",
                div { class: "form-header",
                    h3 { "管理 SKU" }
                    div { class: "actions",
                        if can_write { button { class: "primary", onclick: move |_| editor.set(Some(SkuEditorTarget { goods_id, sku: None })), "新增 SKU" } }
                        button { class: "close-btn", onclick: move |_| on_close.call(()), "关闭" }
                    }
                }
                if let Some(message) = error() { div { class: "alert error", "{message}" } }
                div { class: "table-wrap", table { class: "data-table",
                    thead { tr { th { "SKU" } th { "包装/条码" } th { "单位与换算率" } th { "状态" } th { "操作" } } }
                    tbody {
                        if loading() { tr { td { colspan: "5", class: "muted", "正在加载 SKU…" } } }
                        for sku in skus() {
                            tr { key: "{sku.id}",
                                td { strong { "{sku.sku_code}" } }
                                td { "{sku.package_spec.clone().unwrap_or_default()}" div { class: "muted", "{sku.barcode.clone().unwrap_or_default()}" } }
                                td { "{sku.unit_name} · 1:{sku.conversion_rate}" }
                                td { if sku.active { "启用" } else { "停用" } }
                                td { div { class: "actions",
                                    button { class: "link-button", onclick: { let value = sku.clone(); move |_| master_sku.set(Some(value.clone())) }, "资料" }
                                    if can_write {
                                        button { class: "ghost", onclick: { let value = sku.clone(); move |_| editor.set(Some(SkuEditorTarget { goods_id, sku: Some(value.clone()) })) }, "编辑" }
                                        button {
                                            class: if sku.active { "danger" } else { "secondary" },
                                            onclick: {
                                                let value = sku.clone();
                                                let target = DeactivationTarget { kind: "sku", id: value.id, label: format!("{} {}", value.sku_code, value.package_spec.clone().unwrap_or_default()), active: value.active };
                                                move |_| on_deactivate.call(target.clone())
                                            },
                                            if sku.active { "停用" } else { "启用" }
                                        }
                                    }
                                } }
                            }
                        }
                    }
                } }
                div { class: "form-actions", button { class: "secondary", onclick: move |_| on_close.call(()), "完成" } }
            }
        }
        if let (Some(sku), Some(goods)) = (master_sku(), goods.clone()) {
            crate::sku_master_ui::SkuMasterDialog {
                goods,
                sku,
                user: user.clone(),
                on_close: move |_| master_sku.set(None),
                on_notice,
                on_goods_saved,
            }
        }
        if let Some(target) = editor() {
            SkuEditor {
                target,
                units,
                on_close: move |_| editor.set(None),
                on_saved: move |message| {
                    editor.set(None);
                    local_revision.set(local_revision() + 1);
                    on_notice.call(message);
                },
            }
        }
    }
}

#[component]
fn SkuEditor(
    target: SkuEditorTarget,
    units: Vec<UnitDto>,
    on_close: EventHandler<()>,
    on_saved: EventHandler<String>,
) -> Element {
    let editing = target.sku.is_some();
    let initial = target
        .sku
        .as_ref()
        .map(SkuDraft::from_sku)
        .unwrap_or_else(|| SkuDraft::new(&units));
    let mut draft = use_signal(|| initial);
    let mut saving = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let target = target.clone();

    let save = move |_| {
        if saving() {
            return;
        }
        if draft().code.trim().is_empty() && !editing {
            error.set(Some("SKU 编码不能为空".into()));
            return;
        }
        if draft().unit_name.trim().is_empty() {
            error.set(Some("交易单位不能为空".into()));
            return;
        }
        saving.set(true);
        error.set(None);
        let target = target.clone();
        spawn(async move {
            let api = ApiClient::new();
            let result = if let Some(sku) = target.sku {
                api.update_sku(sku.id, draft().update_request())
                    .await
                    .map(|_| "SKU 已保存".to_string())
            } else {
                api.create_sku(draft().create_request(target.goods_id))
                    .await
                    .map(|_| "SKU 已创建".to_string())
            };
            match result {
                Ok(message) => on_saved.call(message),
                Err(message) => error.set(Some(message)),
            }
            saving.set(false);
        });
    };

    rsx! {
        div { class: "modal-backdrop nested-modal", role: "dialog", aria_modal: "true", aria_label: "SKU 编辑",
            section { class: "panel category-editor",
                div { class: "form-header", h3 { if editing { "编辑 SKU" } else { "新增 SKU" } } button { class: "close-btn", onclick: move |_| on_close.call(()), "关闭" } }
                if let Some(message) = error() { div { class: "alert error", "{message}" } }
                div { class: "form-grid",
                    label { class: "form-field", span { "SKU 编码" } input { value: "{draft().code}", disabled: editing, oninput: move |event| draft.write().code = event.value() } }
                    label { class: "form-field", span { "交易单位 *" }
                        input { list: "sku-unit-options", value: "{draft().unit_name}", oninput: move |event| {
                            let value = event.value();
                            let unit_id = units.iter().find(|unit| unit.name == value).map(|unit| unit.id.to_string()).unwrap_or_default();
                            let mut current = draft.write();
                            current.unit_name = value;
                            current.unit_id = unit_id;
                        } }
                        datalist { id: "sku-unit-options", for unit in units.iter().filter(|unit| unit.active) { option { value: "{unit.name}" } } }
                    }
                    label { class: "form-field", span { "换算率（基本单位 / 交易单位）" } input { inputmode: "decimal", value: "{draft().rate}", oninput: move |event| draft.write().rate = event.value() } }
                    label { class: "form-field", span { "包装规格" } input { value: "{draft().package_spec}", oninput: move |event| draft.write().package_spec = event.value() } }
                    label { class: "form-field", span { "条码" } input { value: "{draft().barcode}", oninput: move |event| draft.write().barcode = event.value() } }
                    p { class: "muted", "SKU 启停请使用列表中的“停用/启用”；存在未审核单据时会阻止停用。" }
                }
                p { class: "muted", "例如基本单位为“枚”，一箱 30 枚时，交易单位填“箱”，换算率填 30。SKU 编码创建后不可修改。" }
                div { class: "form-actions",
                    button { class: "ghost", disabled: saving(), onclick: move |_| on_close.call(()), "取消" }
                    button { class: "primary", disabled: saving(), onclick: save, if saving() { "保存中…" } else { "保存" } }
                }
            }
        }
    }
}

#[component]
fn DeactivationDialog(
    target: DeactivationTarget,
    on_close: EventHandler<()>,
    on_done: EventHandler<String>,
) -> Element {
    let mut impact = use_signal(|| None::<DeactivationImpactDto>);
    let mut loading = use_signal(|| true);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let target_for_load = target.clone();
    let target_active = target.active;
    let target_title = target.label.clone();

    use_effect(move || {
        let target = target_for_load.clone();
        spawn(async move {
            let api = ApiClient::new();
            let result = if target.kind == "goods" {
                api.goods_deactivation_impact(target.id).await
            } else {
                api.sku_deactivation_impact(target.id).await
            };
            match result {
                Ok(value) => impact.set(Some(value)),
                Err(message) => error.set(Some(message)),
            }
            loading.set(false);
        });
    });

    let confirm = move |_| {
        if busy() || impact().is_some_and(|value| value.blocked && target.active) {
            return;
        }
        busy.set(true);
        error.set(None);
        let target = target.clone();
        spawn(async move {
            let api = ApiClient::new();
            // 编辑接口要求完整表单。启停由当前详情构造，避免在确认弹窗中复制编辑字段。
            let was_active = target.active;
            let result = match target.kind {
                "goods" => match api.goods_detail(target.id).await {
                    Ok(goods) => {
                        let mut request = goods_update_request(&goods);
                        request.active = !was_active;
                        api.update_goods(target.id, request).await.map(|_| {
                            if was_active {
                                "物料已停用；SKU 原状态保持不变"
                            } else {
                                "物料已重新启用"
                            }
                        })
                    }
                    Err(message) => Err(message),
                },
                _ => match api.sku_detail(target.id).await {
                    Ok(sku) => {
                        let mut request = sku_update_request(&sku);
                        request.active = !was_active;
                        api.update_sku(target.id, request).await.map(|_| {
                            if was_active {
                                "SKU 已停用"
                            } else {
                                "SKU 已重新启用"
                            }
                        })
                    }
                    Err(message) => Err(message),
                },
            };
            match result {
                Ok(message) => on_done.call(message.to_string()),
                Err(message) => error.set(Some(message)),
            }
            busy.set(false);
        });
    };

    let title = if target_active {
        "停用前检查"
    } else {
        "重新启用"
    };
    let message = if target_active {
        format!("确认停用“{target_title}”？物料停用不会级联修改各 SKU 的启用状态。")
    } else {
        format!("确认重新启用“{target_title}”？物料启用不会自动恢复此前单独停用的 SKU。")
    };
    let blocked = impact().is_some_and(|value| value.blocked) && target_active;
    let dialog_error = error();
    let details = impact().map(|value| {
        rsx! {
            if value.open_stock_bill_count > 0 || value.open_legacy_order_count > 0 {
                div { class: "deactivation-details",
                    if value.open_stock_bill_count > 0 {
                        p { "未审核库存单据（共 {value.open_stock_bill_count} 张）：" {value.open_stock_bills.join("、")} }
                    }
                    if value.open_legacy_order_count > 0 {
                        p { "未完成旧订单（共 {value.open_legacy_order_count} 张）：" {value.open_legacy_orders.join("、")} }
                    }
                    p { "请先审核、关闭或作废这些单据。已审核、执行中、已关闭或已作废单据不阻止停用。" }
                }
            } else if !loading() {
                div { class: "deactivation-details muted", "没有阻止停用的未审核单据；已有业务关联和历史记录会保留。" }
            }
        }
    });

    rsx! {
        ConfirmDialog {
            title: title.to_string(),
            message,
            confirm_label: (if target_active { "确认停用" } else { "确认启用" }).to_string(),
            busy: busy(),
            confirm_disabled: loading() || blocked,
            details,
            error: dialog_error,
            on_cancel: move |_| on_close.call(()),
            on_confirm: confirm,
        }
    }
}

#[component]
fn MergeGoodsDialog(
    source: GoodsDto,
    on_close: EventHandler<()>,
    on_done: EventHandler<String>,
) -> Element {
    let mut targets = use_signal(Vec::<GoodsDto>::new);
    let mut target_id = use_signal(String::new);
    let mut impact = use_signal(|| None::<GoodsMergeImpactDto>);
    let mut loading = use_signal(|| false);
    let mut request_generation = use_signal(|| 0_u64);
    let mut busy = use_signal(|| false);
    let mut acknowledged = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let source_id = source.id;

    use_effect(move || {
        spawn(async move {
            match ApiClient::new().goods().await {
                Ok(items) => targets.set(
                    items
                        .into_iter()
                        .filter(|item| item.id != source_id && item.active)
                        .collect(),
                ),
                Err(message) => error.set(Some(message)),
            }
        });
    });

    let mut load_impact = move |_: ()| {
        let Some(target) = optional_uuid(&target_id()) else {
            impact.set(None);
            return;
        };
        loading.set(true);
        error.set(None);
        impact.set(None);
        acknowledged.set(false);
        let generation = *request_generation.peek() + 1;
        request_generation.set(generation);
        spawn(async move {
            let result = ApiClient::new().goods_merge_impact(source_id, target).await;
            if *request_generation.peek() != generation {
                return;
            }
            match result {
                Ok(value) => impact.set(Some(value)),
                Err(message) => error.set(Some(message)),
            }
            loading.set(false);
        });
    };

    let confirm = move |_| {
        let Some(target) = optional_uuid(&target_id()) else {
            error.set(Some("请选择目标物料".into()));
            return;
        };
        if busy() || !impact().is_some_and(|value| value.allowed) || !acknowledged() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            match ApiClient::new().merge_goods(source_id, target).await {
                Ok(result) => on_done.call(format!(
                    "合并完成：迁移 {} 个 SKU、{} 条物料外部编码",
                    result.moved_sku_count, result.moved_external_mapping_count
                )),
                Err(message) => error.set(Some(message)),
            }
            busy.set(false);
        });
    };

    rsx! {
        div { class: "modal-backdrop", role: "dialog", aria_modal: "true", aria_label: "物料合并",
            section { class: "panel category-editor merge-dialog",
                div { class: "form-header",
                    h3 { "合并物料：{source.goods_code} {source.name}" }
                    button { class: "close-btn", onclick: move |_| on_close.call(()), "关闭" }
                }
                p { class: "muted", "把源物料的全部 SKU 当前归属迁移到目标物料；不合并 SKU，也不改写任何历史单据明细。" }
                label { class: "form-field", span { "目标物料 *" }
                    select {
                        value: "{target_id}",
                        onchange: move |event| {
                            target_id.set(event.value());
                            load_impact(());
                        },
                        option { value: "", "请选择启用且未合并的目标物料" }
                        for item in targets() {
                            option { value: "{item.id}", "{item.goods_code} · {item.name}（{item.base_unit_name}）" }
                        }
                    }
                }
                if loading() { p { class: "muted", "正在检查 SKU、库存、外部编码和未审核单据…" } }
                if let Some(value) = impact() {
                    div { class: "merge-impact",
                        div { class: "merge-stats",
                            span { "SKU：{value.source_sku_count}（启用 {value.active_sku_count}）" }
                            span { "库存记录：{value.stock_row_count} 行 / {value.stock_warehouse_count} 仓" }
                            span { "物料外部编码：{value.external_mapping_count} 条" }
                        }
                        p { class: "history-warning", "{value.history_warning}" }
                        if value.external_mapping_conflict_count > 0 {
                            p { class: "merge-blocker", "外部编码冲突：{value.external_mapping_conflicts.join(\"、\")}" }
                        }
                        for blocker in value.blockers {
                            p { class: "merge-blocker", "{blocker}" }
                        }
                        if value.allowed {
                            label { class: "check-line merge-ack",
                                input { r#type: "checkbox", checked: acknowledged(), onchange: move |event| acknowledged.set(event.checked()) }
                                "我已知晓历史报表按物料汇总的口径会随 SKU 当前归属变化"
                            }
                        }
                    }
                }
                if let Some(message) = error() { div { class: "alert error", "{message}" } }
                div { class: "form-actions",
                    button { class: "secondary", onclick: move |_| on_close.call(()), "取消" }
                    button {
                        class: "primary",
                        disabled: busy() || loading() || !impact().is_some_and(|value| value.allowed) || !acknowledged(),
                        onclick: confirm,
                        if busy() { "合并中…" } else { "确认合并" }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
struct GoodsDraft {
    mode: EditorMode,
    code: String,
    name: String,
    spec: String,
    image: String,
    unit_id: String,
    unit_name: String,
    category_id: String,
    active: bool,
    default_sku_code: String,
    package_spec: String,
    barcode: String,
    flags: GoodsFlagsDto,
}

impl Default for GoodsDraft {
    fn default() -> Self {
        Self {
            mode: EditorMode::Simple,
            code: String::new(),
            name: String::new(),
            spec: String::new(),
            image: String::new(),
            unit_id: String::new(),
            unit_name: String::new(),
            category_id: String::new(),
            active: true,
            default_sku_code: String::new(),
            package_spec: String::new(),
            barcode: String::new(),
            flags: GoodsFlagsDto::default(),
        }
    }
}

impl GoodsDraft {
    fn create(mode: EditorMode, units: &[UnitDto]) -> Self {
        let mut value = Self {
            mode,
            ..Self::default()
        };
        if let Some(unit) = units.iter().find(|unit| unit.active) {
            value.unit_id = unit.id.to_string();
            value.unit_name = unit.name.clone();
        }
        value
    }

    fn from_goods(goods: &GoodsDto) -> Self {
        Self {
            mode: EditorMode::Standard,
            code: goods.goods_code.clone(),
            name: goods.name.clone(),
            spec: goods.spec_base.clone().unwrap_or_default(),
            image: goods.image_url.clone().unwrap_or_default(),
            unit_id: goods
                .base_unit_id
                .map(|id| id.to_string())
                .unwrap_or_default(),
            unit_name: goods.base_unit_name.clone(),
            category_id: goods
                .category_id
                .map(|id| id.to_string())
                .unwrap_or_default(),
            active: goods.active,
            flags: goods.flags,
            ..Self::default()
        }
    }

    fn flag(&self, key: &str) -> bool {
        match key {
            "purchase_allowed" => self.flags.purchase_allowed,
            "sales_allowed" => self.flags.sales_allowed,
            "track_inventory" => self.flags.track_inventory,
            "has_batch" => self.flags.has_batch,
            "has_expire" => self.flags.has_expire,
            "has_serial_number" => self.flags.has_serial_number,
            "is_service" => self.flags.is_service,
            "allow_negative_stock" => self.flags.allow_negative_stock,
            "production_consumable" => self.flags.production_consumable,
            "manufactured" => self.flags.manufactured,
            "is_bom_root" => self.flags.is_bom_root,
            _ => false,
        }
    }

    fn set_flag(&mut self, key: &str, value: bool) {
        match key {
            "purchase_allowed" => self.flags.purchase_allowed = value,
            "sales_allowed" => self.flags.sales_allowed = value,
            "track_inventory" => self.flags.track_inventory = value,
            "has_batch" => self.flags.has_batch = value,
            "has_expire" => self.flags.has_expire = value,
            "has_serial_number" => self.flags.has_serial_number = value,
            "is_service" => self.flags.is_service = value,
            "allow_negative_stock" => self.flags.allow_negative_stock = value,
            "production_consumable" => self.flags.production_consumable = value,
            "manufactured" => self.flags.manufactured = value,
            "is_bom_root" => self.flags.is_bom_root = value,
            _ => {}
        }
    }

    fn create_request(&self) -> CreateGoodsRequest {
        CreateGoodsRequest {
            goods_code: self.code.trim().to_string(),
            name: self.name.trim().to_string(),
            spec_base: optional_text(self.spec.clone()),
            base_unit_id: optional_uuid(&self.unit_id),
            base_unit_name: self.unit_name.trim().to_string(),
            category_id: optional_uuid(&self.category_id),
            flags: self.flags,
        }
    }

    fn update_request(&self) -> UpdateGoodsRequest {
        UpdateGoodsRequest {
            name: self.name.trim().to_string(),
            spec_base: optional_text(self.spec.clone()),
            image_url: optional_text(self.image.clone()),
            base_unit_id: optional_uuid(&self.unit_id),
            base_unit_name: self.unit_name.trim().to_string(),
            category_id: optional_uuid(&self.category_id),
            reference_purchase_price: None,
            reference_sale_price: None,
            flags: self.flags,
            active: self.active,
        }
    }
}

#[derive(Clone, Debug)]
struct SkuDraft {
    code: String,
    unit_id: String,
    unit_name: String,
    rate: String,
    package_spec: String,
    barcode: String,
    active: bool,
}

impl SkuDraft {
    fn new(units: &[UnitDto]) -> Self {
        let (unit_id, unit_name) = units
            .iter()
            .find(|unit| unit.active)
            .map(|unit| (unit.id.to_string(), unit.name.clone()))
            .unwrap_or_default();
        Self {
            code: String::new(),
            unit_id,
            unit_name,
            rate: "1".into(),
            package_spec: String::new(),
            barcode: String::new(),
            active: true,
        }
    }

    fn from_sku(sku: &SkuDto) -> Self {
        Self {
            code: sku.sku_code.clone(),
            unit_id: sku.unit_id.map(|id| id.to_string()).unwrap_or_default(),
            unit_name: sku.unit_name.clone(),
            rate: sku.conversion_rate.clone(),
            package_spec: sku.package_spec.clone().unwrap_or_default(),
            barcode: sku.barcode.clone().unwrap_or_default(),
            active: sku.active,
        }
    }

    fn create_request(&self, goods_id: Uuid) -> CreateSkuRequest {
        CreateSkuRequest {
            goods_id,
            sku_code: self.code.trim().to_string(),
            unit_id: optional_uuid(&self.unit_id),
            unit_name: self.unit_name.trim().to_string(),
            conversion_rate: self.rate.trim().to_string(),
            package_spec: optional_text(self.package_spec.clone()),
            barcode: optional_text(self.barcode.clone()),
        }
    }

    fn update_request(&self) -> UpdateSkuRequest {
        UpdateSkuRequest {
            unit_id: optional_uuid(&self.unit_id),
            unit_name: self.unit_name.trim().to_string(),
            conversion_rate: self.rate.trim().to_string(),
            package_spec: optional_text(self.package_spec.clone()),
            barcode: optional_text(self.barcode.clone()),
            active: self.active,
        }
    }
}

fn goods_update_request(goods: &GoodsDto) -> UpdateGoodsRequest {
    UpdateGoodsRequest {
        name: goods.name.clone(),
        spec_base: goods.spec_base.clone(),
        image_url: goods.image_url.clone(),
        base_unit_id: goods.base_unit_id,
        base_unit_name: goods.base_unit_name.clone(),
        category_id: goods.category_id,
        reference_purchase_price: None,
        reference_sale_price: None,
        flags: goods.flags,
        active: goods.active,
    }
}

fn sku_update_request(sku: &SkuDto) -> UpdateSkuRequest {
    UpdateSkuRequest {
        unit_id: sku.unit_id,
        unit_name: sku.unit_name.clone(),
        conversion_rate: sku.conversion_rate.clone(),
        package_spec: sku.package_spec.clone(),
        barcode: sku.barcode.clone(),
        active: sku.active,
    }
}

fn optional_uuid(value: &str) -> Option<Uuid> {
    Uuid::parse_str(value).ok()
}

fn optional_text(value: String) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

fn empty_goods_page() -> Page<GoodsDto> {
    Page {
        items: Vec::new(),
        total: 0,
        limit: PAGE_LIMIT,
        offset: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goods_draft_trims_optional_fields_and_preserves_flags() {
        let mut draft = GoodsDraft {
            code: " g001 ".into(),
            name: " 鸡蛋 ".into(),
            spec: "  ".into(),
            image: " data:image/png;base64,AA== ".into(),
            category_id: "not-a-uuid".into(),
            ..GoodsDraft::default()
        };
        draft.set_flag("has_batch", true);
        draft.set_flag("has_expire", true);
        let request = draft.create_request();
        assert_eq!(request.goods_code, "g001");
        assert_eq!(request.name, "鸡蛋");
        assert!(request.spec_base.is_none());
        assert!(request.category_id.is_none());
        assert!(request.flags.has_batch && request.flags.has_expire);
        let update = draft.update_request();
        assert_eq!(
            update.image_url.as_deref(),
            Some("data:image/png;base64,AA==")
        );
    }

    #[test]
    fn sku_draft_keeps_decimal_string_for_fixed_point_validation() {
        let mut draft = SkuDraft::new(&[]);
        draft.rate = "30.000000".into();
        draft.package_spec = " 30枚/箱 ".into();
        let request = draft.create_request(Uuid::now_v7());
        assert_eq!(request.conversion_rate, "30.000000");
        assert_eq!(request.package_spec.as_deref(), Some("30枚/箱"));
    }
}
