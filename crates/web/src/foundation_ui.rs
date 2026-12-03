use dioxus::prelude::*;
use jxc_contracts::*;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::{api::ApiClient, settings_ui::SettingsPanel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FoundationTab {
    Company,
    Departments,
    Employees,
    UnitGroups,
    Dictionaries,
    Settings,
}

#[component]
pub fn FoundationPage(
    user: CurrentUser,
    on_notice: EventHandler<String>,
    on_company_saved: EventHandler<CompanyDto>,
) -> Element {
    let mut tab = use_signal(|| FoundationTab::Company);
    let revision = use_signal(|| 0_u64);
    let admin = user.is_admin();
    let tabs = [
        (FoundationTab::Company, "公司"),
        (FoundationTab::Departments, "部门"),
        (FoundationTab::Employees, "人员"),
        (FoundationTab::UnitGroups, "单位组"),
        (FoundationTab::Dictionaries, "基础字典"),
        (FoundationTab::Settings, "系统参数"),
    ];

    rsx! {
        div {
            div { class: "panel-header",
                div {
                    h3 { "基础配置" }
                    span { class: "muted", "通用主数据与系统参数，修改操作仅管理员可用" }
                }
            }
            div { class: "tabs",
                for (value, label) in tabs {
                    button {
                        key: "{value:?}",
                        class: if tab() == value { "active" } else { "" },
                        onclick: move |_| tab.set(value),
                        "{label}"
                    }
                }
            }
            match tab() {
                FoundationTab::Company => rsx! { CompanyPanel { admin, revision, on_notice, on_company_saved } },
                FoundationTab::Departments => rsx! { DepartmentsPanel { admin, revision, on_notice } },
                FoundationTab::Employees => rsx! { EmployeesPanel { admin, revision, on_notice } },
                FoundationTab::UnitGroups => rsx! { UnitGroupsPanel { admin, revision, on_notice } },
                FoundationTab::Dictionaries => rsx! { DictionariesPanel { admin, revision, on_notice } },
                FoundationTab::Settings => rsx! { SettingsPanel { admin, revision, on_notice } },
            }
        }
    }
}

#[component]
fn CompanyPanel(
    admin: bool,
    revision: Signal<u64>,
    on_notice: EventHandler<String>,
    on_company_saved: EventHandler<CompanyDto>,
) -> Element {
    let mut company = use_signal(|| None::<CompanyDto>);
    let mut loading = use_signal(|| true);
    let mut editing = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    use_effect(move || {
        let _ = revision();
        loading.set(true);
        error.set(None);
        spawn(async move {
            match ApiClient::new().company().await {
                Ok(value) => company.set(Some(value)),
                Err(message) => error.set(Some(message)),
            }
            loading.set(false);
        });
    });

    rsx! {
        div { class: "panel",
            div { class: "panel-header",
                div {
                    h3 { "公司信息" }
                    span { class: "muted", "当前公司（租户）的基础档案，所有用户可查看" }
                }
                div { class: "toolbar",
                    button {
                        class: "ghost",
                        onclick: move |_| revision.set(revision() + 1),
                        "刷新"
                    }
                    if admin {
                        button {
                            class: "primary",
                            disabled: company().is_none(),
                            onclick: move |_| editing.set(true),
                            "编辑公司信息"
                        }
                    }
                }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            if editing() {
                if let Some(value) = company() {
                    CompanyEditor {
                        value,
                        on_saved: move |saved: CompanyDto| {
                            on_company_saved.call(saved.clone());
                            company.set(Some(saved));
                            editing.set(false);
                            on_notice.call("公司信息已更新".into());
                        },
                        on_cancel: move |_| editing.set(false),
                    }
                }
            } else if loading() {
                div { class: "loading", "正在加载公司信息…" }
            } else if let Some(value) = company() {
                div { class: "company-details",
                    section { class: "company-section",
                        h4 { "基本信息" }
                        div { class: "form-grid",
                            label { strong { "公司名称" } span { "{value.name}" } }
                            label {
                                strong { "公司简称" }
                                span { { value.short_name.as_deref().unwrap_or("未填写") } }
                            }
                            label {
                                strong { "统一社会信用代码" }
                                span { { value.unified_social_credit_code.as_deref().unwrap_or("未填写") } }
                            }
                        }
                    }
                    section { class: "company-section",
                        h4 { "联系信息" }
                        div { class: "form-grid",
                            label {
                                strong { "联系人" }
                                span { { value.contact_name.as_deref().unwrap_or("未填写") } }
                            }
                            label {
                                strong { "联系电话" }
                                span { { value.phone.as_deref().unwrap_or("未填写") } }
                            }
                            label {
                                strong { "电子邮箱" }
                                span { { value.email.as_deref().unwrap_or("未填写") } }
                            }
                            label { class: "span-2",
                                strong { "公司地址" }
                                span { { value.address.as_deref().unwrap_or("未填写") } }
                            }
                        }
                    }
                    section { class: "company-section",
                        h4 { "开票信息" }
                        div { class: "form-grid",
                            label {
                                strong { "开票名称" }
                                span { { value.invoice_title.as_deref().unwrap_or("未填写") } }
                            }
                            label {
                                strong { "纳税人识别号" }
                                span { { value.tax_number.as_deref().unwrap_or("未填写") } }
                            }
                            label { class: "span-2",
                                strong { "开票地址" }
                                span { { value.invoice_address.as_deref().unwrap_or("未填写") } }
                            }
                            label {
                                strong { "开票电话" }
                                span { { value.invoice_phone.as_deref().unwrap_or("未填写") } }
                            }
                            label {
                                strong { "开票邮箱" }
                                span { { value.invoice_email.as_deref().unwrap_or("未填写") } }
                            }
                        }
                    }
                    section { class: "company-section",
                        h4 { "银行账户" }
                        div { class: "form-grid",
                            label {
                                strong { "开户银行" }
                                span { { value.bank_name.as_deref().unwrap_or("未填写") } }
                            }
                            label {
                                strong { "银行账户名称" }
                                span { { value.bank_account_name.as_deref().unwrap_or("未填写") } }
                            }
                            label { class: "span-2",
                                strong { "银行账号" }
                                span { { value.bank_account_no.as_deref().unwrap_or("未填写") } }
                            }
                        }
                    }
                    section { class: "company-section",
                        h4 { "备注与租户" }
                        div { class: "form-grid",
                            label { class: "span-2",
                                strong { "备注" }
                                span { { value.remark.as_deref().unwrap_or("未填写") } }
                            }
                            label { class: "span-2", strong { "租户编号" } span { "{value.tenant_id}" } }
                            label {
                                strong { "创建时间" }
                                span { { value.created_at.format("%Y-%m-%d %H:%M").to_string() } }
                            }
                            label {
                                strong { "更新时间" }
                                span { { value.updated_at.format("%Y-%m-%d %H:%M").to_string() } }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn CompanyEditor(
    value: CompanyDto,
    on_saved: EventHandler<CompanyDto>,
    on_cancel: EventHandler<()>,
) -> Element {
    let mut name = use_signal(|| value.name.clone());
    let mut short_name = use_signal(|| value.short_name.clone().unwrap_or_default());
    let mut credit_code =
        use_signal(|| value.unified_social_credit_code.clone().unwrap_or_default());
    let mut contact_name = use_signal(|| value.contact_name.clone().unwrap_or_default());
    let mut phone = use_signal(|| value.phone.clone().unwrap_or_default());
    let mut email = use_signal(|| value.email.clone().unwrap_or_default());
    let mut address = use_signal(|| value.address.clone().unwrap_or_default());
    let mut invoice_title = use_signal(|| value.invoice_title.clone().unwrap_or_default());
    let mut tax_number = use_signal(|| value.tax_number.clone().unwrap_or_default());
    let mut invoice_address = use_signal(|| value.invoice_address.clone().unwrap_or_default());
    let mut invoice_phone = use_signal(|| value.invoice_phone.clone().unwrap_or_default());
    let mut invoice_email = use_signal(|| value.invoice_email.clone().unwrap_or_default());
    let mut bank_name = use_signal(|| value.bank_name.clone().unwrap_or_default());
    let mut bank_account_name = use_signal(|| value.bank_account_name.clone().unwrap_or_default());
    let mut bank_account_no = use_signal(|| value.bank_account_no.clone().unwrap_or_default());
    let mut remark = use_signal(|| value.remark.clone().unwrap_or_default());
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    rsx! {
        form {
            class: "panel category-editor company-editor",
            onsubmit: move |event| {
                event.prevent_default();
                if busy() {
                    return;
                }
                if name().trim().is_empty() {
                    error.set(Some("公司名称不能为空".into()));
                    return;
                }
                let request = SaveCompanyRequest {
                    name: name().trim().into(),
                    short_name: crate::catalog_ui::optional(short_name()),
                    unified_social_credit_code: crate::catalog_ui::optional(credit_code()),
                    contact_name: crate::catalog_ui::optional(contact_name()),
                    phone: crate::catalog_ui::optional(phone()),
                    email: crate::catalog_ui::optional(email()),
                    address: crate::catalog_ui::optional(address()),
                    invoice_title: crate::catalog_ui::optional(invoice_title()),
                    tax_number: crate::catalog_ui::optional(tax_number()),
                    invoice_address: crate::catalog_ui::optional(invoice_address()),
                    invoice_phone: crate::catalog_ui::optional(invoice_phone()),
                    invoice_email: crate::catalog_ui::optional(invoice_email()),
                    bank_name: crate::catalog_ui::optional(bank_name()),
                    bank_account_name: crate::catalog_ui::optional(bank_account_name()),
                    bank_account_no: crate::catalog_ui::optional(bank_account_no()),
                    remark: crate::catalog_ui::optional(remark()),
                };
                busy.set(true);
                error.set(None);
                spawn(async move {
                    match ApiClient::new().save_company(request).await {
                        Ok(saved) => on_saved.call(saved),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            div { class: "panel-header",
                h3 { "编辑公司信息" }
                button { r#type: "button", class: "ghost", disabled: busy(), onclick: move |_| on_cancel.call(()), "关闭" }
            }
            section { class: "company-section",
                h4 { "基本信息" }
                div { class: "form-grid",
                    label { "公司名称"
                        input { value: "{name}", maxlength: "200", oninput: move |event| name.set(event.value()) }
                    }
                    label { "公司简称"
                        input { value: "{short_name}", maxlength: "100", oninput: move |event| short_name.set(event.value()) }
                    }
                    label { class: "span-2", "统一社会信用代码"
                        input { value: "{credit_code}", maxlength: "32", oninput: move |event| credit_code.set(event.value()) }
                    }
                }
            }
            section { class: "company-section",
                h4 { "联系信息" }
                div { class: "form-grid",
                    label { "联系人"
                        input { value: "{contact_name}", maxlength: "100", oninput: move |event| contact_name.set(event.value()) }
                    }
                    label { "联系电话"
                        input { value: "{phone}", maxlength: "50", oninput: move |event| phone.set(event.value()) }
                    }
                    label { "电子邮箱"
                        input { r#type: "email", value: "{email}", maxlength: "254", oninput: move |event| email.set(event.value()) }
                    }
                    label { class: "span-2", "公司地址"
                        textarea { value: "{address}", maxlength: "500", oninput: move |event| address.set(event.value()) }
                    }
                }
            }
            section { class: "company-section",
                h4 { "开票信息" }
                div { class: "form-grid",
                    label { "开票名称"
                        input { value: "{invoice_title}", maxlength: "200", oninput: move |event| invoice_title.set(event.value()) }
                    }
                    label { "纳税人识别号"
                        input { value: "{tax_number}", maxlength: "32", oninput: move |event| tax_number.set(event.value()) }
                    }
                    label { class: "span-2", "开票地址"
                        textarea { value: "{invoice_address}", maxlength: "500", oninput: move |event| invoice_address.set(event.value()) }
                    }
                    label { "开票电话"
                        input { value: "{invoice_phone}", maxlength: "50", oninput: move |event| invoice_phone.set(event.value()) }
                    }
                    label { "开票邮箱"
                        input { r#type: "email", value: "{invoice_email}", maxlength: "254", oninput: move |event| invoice_email.set(event.value()) }
                    }
                }
            }
            section { class: "company-section",
                h4 { "银行账户" }
                div { class: "form-grid",
                    label { "开户银行"
                        input { value: "{bank_name}", maxlength: "200", oninput: move |event| bank_name.set(event.value()) }
                    }
                    label { "银行账户名称"
                        input { value: "{bank_account_name}", maxlength: "200", oninput: move |event| bank_account_name.set(event.value()) }
                    }
                    label { class: "span-2", "银行账号"
                        input { value: "{bank_account_no}", maxlength: "64", oninput: move |event| bank_account_no.set(event.value()) }
                    }
                }
            }
            section { class: "company-section",
                h4 { "备注" }
                div { class: "form-grid",
                    label { class: "span-2", "备注"
                        textarea { value: "{remark}", maxlength: "1000", oninput: move |event| remark.set(event.value()) }
                    }
                }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions",
                button { r#type: "button", class: "ghost", disabled: busy(), onclick: move |_| on_cancel.call(()), "取消" }
                button { r#type: "submit", class: "primary", disabled: busy(), "保存公司信息" }
            }
        }
    }
}

#[component]
fn DepartmentsPanel(
    admin: bool,
    revision: Signal<u64>,
    on_notice: EventHandler<String>,
) -> Element {
    let mut items = use_signal(Vec::<DepartmentDto>::new);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut editor = use_signal(|| None::<Option<DepartmentDto>>);

    use_effect(move || {
        let _ = revision();
        loading.set(true);
        error.set(None);
        spawn(async move {
            match ApiClient::new().departments().await {
                Ok(value) => items.set(value),
                Err(message) => error.set(Some(message)),
            }
            loading.set(false);
        });
    });

    let saved = move |message: String| {
        editor.set(None);
        revision.set(revision() + 1);
        on_notice.call(message);
    };

    rsx! {
        div { class: "panel",
            div { class: "panel-header",
                div {
                    h3 { "部门档案" }
                    span { class: "muted", "支持上级部门和层级关系" }
                }
                div { class: "toolbar",
                    button { class: "ghost", onclick: move |_| revision.set(revision() + 1), "刷新" }
                    if admin {
                        button { class: "primary", onclick: move |_| editor.set(Some(None)), "新增部门" }
                    }
                }
            }
            if let Some(value) = editor() {
                DepartmentEditor {
                    value,
                    departments: items(),
                    on_saved: saved,
                    on_cancel: move |_| editor.set(None),
                }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            if loading() {
                div { class: "loading", "正在加载部门…" }
            } else {
                div { class: "table-wrap", table {
                    thead { tr { th { "编码" } th { "名称" } th { "上级部门" } th { "状态" } th { "操作" } } }
                    tbody {
                        for item in items() {
                            tr { key: "{item.id}",
                                td { strong { "{item.code}" } }
                                td { "{item.name}" }
                                td { {department_name(&items(), item.parent_id)} }
                                td { StatusTag { active: item.active } }
                                td {
                                    if admin {
                                        button {
                                            class: "ghost",
                                            onclick: {
                                                let value = item.clone();
                                                move |_| editor.set(Some(Some(value.clone())))
                                            },
                                            "编辑"
                                        }
                                    }
                                }
                            }
                        }
                    }
                } }
                if items().is_empty() { div { class: "empty", "暂无部门档案。" } }
            }
        }
    }
}

#[component]
fn DepartmentEditor(
    value: Option<DepartmentDto>,
    departments: Vec<DepartmentDto>,
    on_saved: EventHandler<String>,
    on_cancel: EventHandler<()>,
) -> Element {
    let existing = value.clone();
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
    let mut parent_id = use_signal(|| {
        existing
            .as_ref()
            .and_then(|item| item.parent_id)
            .map(|id| id.to_string())
            .unwrap_or_default()
    });
    let mut active = use_signal(|| existing.as_ref().map(|item| item.active).unwrap_or(true));
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let existing_id = existing.as_ref().map(|item| item.id);

    rsx! {
        form {
            class: "panel category-editor",
            onsubmit: move |event| {
                event.prevent_default();
                if code().trim().is_empty() || name().trim().is_empty() {
                    error.set(Some("部门编码和名称不能为空".into()));
                    return;
                }
                let request = SaveDepartmentRequest {
                    code: code().trim().into(),
                    name: name().trim().into(),
                    parent_id: crate::catalog_ui::optional_uuid(&parent_id()),
                    active: active(),
                };
                busy.set(true);
                error.set(None);
                spawn(async move {
                    let result = if let Some(id) = existing_id {
                        ApiClient::new().update_department(id, request).await
                    } else {
                        ApiClient::new().create_department(request).await
                    };
                    match result {
                        Ok(_) => on_saved.call(if existing_id.is_some() { "部门已更新".into() } else { "部门已创建".into() }),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            div { class: "panel-header",
                h3 { if existing.is_some() { "编辑部门" } else { "新增部门" } }
                button { r#type: "button", class: "ghost", onclick: move |_| on_cancel.call(()), "关闭" }
            }
            div { class: "form-grid",
                label { "部门编码" input { value: "{code}", disabled: existing.is_some(), oninput: move |event| code.set(event.value()) } }
                label { "部门名称" input { value: "{name}", oninput: move |event| name.set(event.value()) } }
                label { "上级部门"
                    select { value: "{parent_id}", onchange: move |event| parent_id.set(event.value()),
                        option { value: "", "顶级部门" }
                        for item in departments {
                            if existing_id != Some(item.id) {
                                option { key: "{item.id}", value: "{item.id}", "{item.name}" }
                            }
                        }
                    }
                }
                label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用" }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions", button { class: "primary", disabled: busy(), "保存部门" } }
        }
    }
}

#[component]
fn EmployeesPanel(admin: bool, revision: Signal<u64>, on_notice: EventHandler<String>) -> Element {
    let mut items = use_signal(Vec::<EmployeeDto>::new);
    let mut departments = use_signal(Vec::<DepartmentDto>::new);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut editor = use_signal(|| None::<Option<EmployeeDto>>);

    use_effect(move || {
        let _ = revision();
        loading.set(true);
        error.set(None);
        spawn(async move {
            let api = ApiClient::new();
            match (api.employees().await, api.departments().await) {
                (Ok(value), Ok(department_items)) => {
                    items.set(value);
                    departments.set(department_items);
                }
                (Err(message), _) | (_, Err(message)) => error.set(Some(message)),
            }
            loading.set(false);
        });
    });

    let saved = move |message: String| {
        editor.set(None);
        revision.set(revision() + 1);
        on_notice.call(message);
    };

    rsx! {
        div { class: "panel",
            div { class: "panel-header",
                div {
                    h3 { "人员档案" }
                    span { class: "muted", "采购、销售、仓管、财务等业务角色" }
                }
                div { class: "toolbar",
                    button { class: "ghost", onclick: move |_| revision.set(revision() + 1), "刷新" }
                    if admin {
                        button { class: "primary", onclick: move |_| editor.set(Some(None)), "新增人员" }
                    }
                }
            }
            if let Some(value) = editor() {
                EmployeeEditor {
                    value,
                    departments: departments(),
                    on_saved: saved,
                    on_cancel: move |_| editor.set(None),
                }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            if loading() {
                div { class: "loading", "正在加载人员…" }
            } else {
                div { class: "table-wrap", table {
                    thead { tr { th { "编码" } th { "姓名" } th { "所属部门" } th { "角色" } th { "手机号" } th { "状态" } th { "操作" } } }
                    tbody {
                        for item in items() {
                            tr { key: "{item.id}",
                                td { strong { "{item.code}" } }
                                td { "{item.name}" }
                                td { {department_name(&departments(), item.department_id)} }
                                td { {role_names(&item.roles)} }
                                td { {item.phone.clone().unwrap_or_else(|| "—".into())} }
                                td { StatusTag { active: item.active } }
                                td {
                                    if admin {
                                        button {
                                            class: "ghost",
                                            onclick: {
                                                let value = item.clone();
                                                move |_| editor.set(Some(Some(value.clone())))
                                            },
                                            "编辑"
                                        }
                                    }
                                }
                            }
                        }
                    }
                } }
                if items().is_empty() { div { class: "empty", "暂无人员档案。" } }
            }
        }
    }
}

#[component]
fn EmployeeEditor(
    value: Option<EmployeeDto>,
    departments: Vec<DepartmentDto>,
    on_saved: EventHandler<String>,
    on_cancel: EventHandler<()>,
) -> Element {
    let existing = value.clone();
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
    let mut department_id = use_signal(|| {
        existing
            .as_ref()
            .and_then(|item| item.department_id)
            .map(|id| id.to_string())
            .unwrap_or_default()
    });
    let mut roles = use_signal(|| {
        existing
            .as_ref()
            .map(|item| item.roles.clone())
            .unwrap_or_default()
    });
    let mut phone = use_signal(|| {
        existing
            .as_ref()
            .and_then(|item| item.phone.clone())
            .unwrap_or_default()
    });
    let mut active = use_signal(|| existing.as_ref().map(|item| item.active).unwrap_or(true));
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let existing_id = existing.as_ref().map(|item| item.id);

    rsx! {
        form {
            class: "panel category-editor",
            onsubmit: move |event| {
                event.prevent_default();
                if code().trim().is_empty() || name().trim().is_empty() {
                    error.set(Some("人员编码和姓名不能为空".into()));
                    return;
                }
                if roles().is_empty() {
                    error.set(Some("请至少选择一个业务角色".into()));
                    return;
                }
                let request = SaveEmployeeRequest {
                    code: code().trim().into(),
                    name: name().trim().into(),
                    department_id: crate::catalog_ui::optional_uuid(&department_id()),
                    roles: roles(),
                    phone: crate::catalog_ui::optional(phone()),
                    active: active(),
                };
                busy.set(true);
                error.set(None);
                spawn(async move {
                    let result = if let Some(id) = existing_id {
                        ApiClient::new().update_employee(id, request).await
                    } else {
                        ApiClient::new().create_employee(request).await
                    };
                    match result {
                        Ok(_) => on_saved.call(if existing_id.is_some() { "人员已更新".into() } else { "人员已创建".into() }),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            div { class: "panel-header",
                h3 { if existing.is_some() { "编辑人员" } else { "新增人员" } }
                button { r#type: "button", class: "ghost", onclick: move |_| on_cancel.call(()), "关闭" }
            }
            div { class: "form-grid",
                label { "人员编码" input { value: "{code}", disabled: existing.is_some(), oninput: move |event| code.set(event.value()) } }
                label { "姓名" input { value: "{name}", oninput: move |event| name.set(event.value()) } }
                label { "所属部门"
                    select { value: "{department_id}", onchange: move |event| department_id.set(event.value()),
                        option { value: "", "未分配" }
                        for item in departments {
                            option { key: "{item.id}", value: "{item.id}", "{item.name}" }
                        }
                    }
                }
                label { "手机号" input { value: "{phone}", oninput: move |event| phone.set(event.value()) } }
                label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用" }
            }
            fieldset { class: "role-fieldset",
                legend { "业务角色" }
                div { class: "filter-controls",
                    for role in EmployeeRole::ALL {
                        label { class: "check-line", key: "{role:?}",
                            input {
                                r#type: "checkbox",
                                checked: roles().contains(&role),
                                onchange: move |event| {
                                    let mut next = roles();
                                    if event.checked() {
                                        if !next.contains(&role) { next.push(role); }
                                    } else {
                                        next.retain(|item| *item != role);
                                    }
                                    roles.set(next);
                                },
                            }
                            "{role_label(role)}"
                        }
                    }
                }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions", button { class: "primary", disabled: busy(), "保存人员" } }
        }
    }
}

#[component]
fn UnitGroupsPanel(admin: bool, revision: Signal<u64>, on_notice: EventHandler<String>) -> Element {
    let mut items = use_signal(Vec::<UnitGroupDto>::new);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut editor = use_signal(|| None::<Option<UnitGroupDto>>);

    use_effect(move || {
        let _ = revision();
        loading.set(true);
        error.set(None);
        spawn(async move {
            match ApiClient::new().unit_groups().await {
                Ok(value) => items.set(value),
                Err(message) => error.set(Some(message)),
            }
            loading.set(false);
        });
    });

    let saved = move |message: String| {
        editor.set(None);
        revision.set(revision() + 1);
        on_notice.call(message);
    };

    rsx! {
        div { class: "panel",
            div { class: "panel-header",
                div {
                    h3 { "计量单位组" }
                    span { class: "muted", "单位组是模板；商品实际主辅单位换算在商品档案中维护" }
                }
                div { class: "toolbar",
                    button { class: "ghost", onclick: move |_| revision.set(revision() + 1), "刷新" }
                    if admin {
                        button { class: "primary", onclick: move |_| editor.set(Some(None)), "新增单位组" }
                    }
                }
            }
            if let Some(value) = editor() {
                UnitGroupEditor { value, on_saved: saved, on_cancel: move |_| editor.set(None) }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            if loading() {
                div { class: "loading", "正在加载单位组…" }
            } else {
                div { class: "table-wrap", table {
                    thead { tr { th { "编码" } th { "名称" } th { "基准单位" } th { "单位数量" } th { "状态" } th { "操作" } } }
                    tbody {
                        for item in items() {
                            tr { key: "{item.id}",
                                td { strong { "{item.code}" } }
                                td { "{item.name}" }
                                td { {item.units.iter().find(|unit| unit.is_base && unit.active).map(|unit| unit.name.clone()).unwrap_or_else(|| "—".into())} }
                                td { "{item.units.len()}" }
                                td { StatusTag { active: item.active } }
                                td {
                                    if admin {
                                        button {
                                            class: "ghost",
                                            onclick: {
                                                let value = item.clone();
                                                move |_| editor.set(Some(Some(value.clone())))
                                            },
                                            "编辑"
                                        }
                                    }
                                }
                            }
                        }
                    }
                } }
                if items().is_empty() { div { class: "empty", "暂无计量单位组。" } }
            }
        }
    }
}

#[derive(Clone)]
struct UnitDraft {
    id: Option<Uuid>,
    name: String,
    factor: String,
    is_base: bool,
    active: bool,
}

#[component]
fn UnitGroupEditor(
    value: Option<UnitGroupDto>,
    on_saved: EventHandler<String>,
    on_cancel: EventHandler<()>,
) -> Element {
    let existing = value.clone();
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
    let mut active = use_signal(|| existing.as_ref().map(|item| item.active).unwrap_or(true));
    let mut units = use_signal(|| {
        existing
            .as_ref()
            .map(|item| {
                item.units
                    .iter()
                    .map(|unit| UnitDraft {
                        id: unit.id,
                        name: unit.name.clone(),
                        factor: unit.factor_to_base.to_string(),
                        is_base: unit.is_base,
                        active: unit.active,
                    })
                    .collect()
            })
            .unwrap_or_else(|| {
                vec![UnitDraft {
                    id: None,
                    name: "基本单位".into(),
                    factor: "1".into(),
                    is_base: true,
                    active: true,
                }]
            })
    });
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let existing_id = existing.as_ref().map(|item| item.id);

    rsx! {
        form {
            class: "panel category-editor",
            onsubmit: move |event| {
                event.prevent_default();
                if code().trim().is_empty() || name().trim().is_empty() {
                    error.set(Some("单位组编码和名称不能为空".into()));
                    return;
                }
                let mut parsed = Vec::new();
                for unit in units() {
                    if unit.name.trim().is_empty() {
                        error.set(Some("单位名称不能为空".into()));
                        return;
                    }
                    let factor = match unit.factor.trim().parse::<Decimal>() {
                        Ok(value) if value > Decimal::ZERO => value,
                        _ => {
                            error.set(Some("换算率必须是大于 0 的数字，基准单位必须为 1".into()));
                            return;
                        }
                    };
                    if unit.is_base && factor != Decimal::ONE {
                        error.set(Some("基准单位换算率必须为 1".into()));
                        return;
                    }
                    parsed.push(UnitGroupUnitDto {
                        id: unit.id,
                        name: unit.name.trim().into(),
                        factor_to_base: factor,
                        is_base: unit.is_base,
                        active: unit.active,
                    });
                }
                if parsed.iter().filter(|unit| unit.is_base && unit.active).count() != 1 {
                    error.set(Some("每个单位组必须且只能有一个启用的基准单位".into()));
                    return;
                }
                let request = SaveUnitGroupRequest {
                    code: code().trim().into(),
                    name: name().trim().into(),
                    active: active(),
                    units: parsed,
                };
                busy.set(true);
                error.set(None);
                spawn(async move {
                    let result = if let Some(id) = existing_id {
                        ApiClient::new().update_unit_group(id, request).await
                    } else {
                        ApiClient::new().create_unit_group(request).await
                    };
                    match result {
                        Ok(_) => on_saved.call(if existing_id.is_some() { "单位组已更新".into() } else { "单位组已创建".into() }),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            div { class: "panel-header",
                h3 { if existing.is_some() { "编辑单位组" } else { "新增单位组" } }
                button { r#type: "button", class: "ghost", onclick: move |_| on_cancel.call(()), "关闭" }
            }
            div { class: "form-grid",
                label { "单位组编码" input { value: "{code}", disabled: existing.is_some(), oninput: move |event| code.set(event.value()) } }
                label { "单位组名称" input { value: "{name}", oninput: move |event| name.set(event.value()) } }
                label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用" }
            }
            div { class: "panel-header unit-editor-header",
                h3 { "单位与换算率" }
                button {
                    r#type: "button",
                    class: "secondary",
                    onclick: move |_| {
                        let mut next = units();
                        next.push(UnitDraft { id: None, name: String::new(), factor: "1".into(), is_base: false, active: true });
                        units.set(next);
                    },
                    "添加单位"
                }
            }
            div { class: "table-wrap", table {
                thead { tr { th { "单位名称" } th { "换算率" } th { "基准" } th { "启用" } th { "操作" } } }
                tbody {
                    for (index, unit) in units().iter().cloned().enumerate() {
                        tr { key: "{index}",
                            td { input { value: "{unit.name}", oninput: move |event| { let mut next = units(); next[index].name = event.value(); units.set(next); } } }
                            td { input { value: "{unit.factor}", oninput: move |event| { let mut next = units(); next[index].factor = event.value(); units.set(next); } } }
                            td {
                                button {
                                    r#type: "button",
                                    class: if unit.is_base { "primary" } else { "ghost" },
                                    onclick: move |_| {
                                        let mut next = units();
                                        for (position, item) in next.iter_mut().enumerate() {
                                            item.is_base = position == index;
                                            if item.is_base { item.active = true; }
                                        }
                                        units.set(next);
                                    },
                                    if unit.is_base { "基准单位" } else { "设基准" }
                                }
                            }
                            td { input { r#type: "checkbox", checked: unit.active, onchange: move |event| { let mut next = units(); next[index].active = event.checked(); units.set(next); } } }
                            td {
                                button {
                                    r#type: "button",
                                    class: "ghost",
                                    disabled: units().len() == 1,
                                    onclick: move |_| { let mut next = units(); next.remove(index); units.set(next); },
                                    "移除"
                                }
                            }
                        }
                    }
                }
            } }
            p { class: "muted", "换算率表示 1 个该单位等于多少个基准单位。例如：1 箱 = 12 个，则箱的换算率为 12。" }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions", button { class: "primary", disabled: busy(), "保存单位组" } }
        }
    }
}

#[component]
fn DictionariesPanel(
    admin: bool,
    revision: Signal<u64>,
    on_notice: EventHandler<String>,
) -> Element {
    let mut items = use_signal(Vec::<DictionaryEntryDto>::new);
    let mut filter = use_signal(|| None::<DictionaryType>);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut editor = use_signal(|| None::<Option<DictionaryEntryDto>>);

    use_effect(move || {
        let _ = revision();
        loading.set(true);
        error.set(None);
        spawn(async move {
            match ApiClient::new().dictionary_entries().await {
                Ok(value) => items.set(value),
                Err(message) => error.set(Some(message)),
            }
            loading.set(false);
        });
    });

    let saved = move |message: String| {
        editor.set(None);
        revision.set(revision() + 1);
        on_notice.call(message);
    };
    let visible: Vec<_> = items()
        .into_iter()
        .filter(|item| filter().is_none_or(|kind| item.dictionary_type == kind))
        .collect();

    rsx! {
        div { class: "panel",
            div { class: "panel-header",
                div {
                    h3 { "基础字典" }
                    span { class: "muted", "地区、结算方式、出入库类型、币种和价格等级" }
                }
                div { class: "toolbar",
                    button { class: "ghost", onclick: move |_| revision.set(revision() + 1), "刷新" }
                    if admin {
                        button { class: "primary", onclick: move |_| editor.set(Some(None)), "新增字典项" }
                    }
                }
            }
            div { class: "filter-controls",
                select { value: "{filter().map(|kind| kind.as_str().to_string()).unwrap_or_default()}", onchange: move |event| filter.set(DictionaryType::parse(&event.value()).ok()),
                    option { value: "", "全部字典" }
                    for kind in DictionaryType::ALL {
                        option { value: "{kind.as_str()}", "{dictionary_label(kind)}" }
                    }
                }
            }
            if let Some(value) = editor() {
                DictionaryEditor { value, on_saved: saved, on_cancel: move |_| editor.set(None) }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            if loading() {
                div { class: "loading", "正在加载字典…" }
            } else {
                div { class: "table-wrap", table {
                    thead { tr { th { "类型" } th { "编码" } th { "名称" } th { "排序" } th { "状态" } th { "操作" } } }
                    tbody {
                        for item in visible {
                            tr { key: "{item.id}",
                                td { "{dictionary_label(item.dictionary_type)}" }
                                td { strong { "{item.code}" } }
                                td { "{item.name}" }
                                td { "{item.sort_order}" }
                                td { StatusTag { active: item.active } }
                                td {
                                    if admin {
                                        button {
                                            class: "ghost",
                                            onclick: {
                                                let value = item.clone();
                                                move |_| editor.set(Some(Some(value.clone())))
                                            },
                                            "编辑"
                                        }
                                    }
                                }
                            }
                        }
                    }
                } }
                if items().is_empty() { div { class: "empty", "暂无字典项。" } }
            }
        }
    }
}

#[component]
fn DictionaryEditor(
    value: Option<DictionaryEntryDto>,
    on_saved: EventHandler<String>,
    on_cancel: EventHandler<()>,
) -> Element {
    let existing = value.clone();
    let mut kind = use_signal(|| {
        existing
            .as_ref()
            .map(|item| item.dictionary_type)
            .unwrap_or(DictionaryType::Region)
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
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let existing_id = existing.as_ref().map(|item| item.id);

    rsx! {
        form {
            class: "panel category-editor",
            onsubmit: move |event| {
                event.prevent_default();
                if code().trim().is_empty() || name().trim().is_empty() {
                    error.set(Some("字典编码和名称不能为空".into()));
                    return;
                }
                let order = match sort_order().trim().parse::<i32>() {
                    Ok(value) if (0..=9999).contains(&value) => value,
                    _ => { error.set(Some("排序必须是 0 到 9999 的整数".into())); return; }
                };
                let request = SaveDictionaryEntryRequest {
                    dictionary_type: kind(),
                    code: code().trim().into(),
                    name: name().trim().into(),
                    sort_order: order,
                    active: active(),
                };
                busy.set(true);
                error.set(None);
                spawn(async move {
                    let result = if let Some(id) = existing_id {
                        ApiClient::new().update_dictionary_entry(id, request).await
                    } else {
                        ApiClient::new().create_dictionary_entry(request).await
                    };
                    match result {
                        Ok(_) => on_saved.call(if existing_id.is_some() { "字典项已更新".into() } else { "字典项已创建".into() }),
                        Err(message) => error.set(Some(message)),
                    }
                    busy.set(false);
                });
            },
            div { class: "panel-header",
                h3 { if existing.is_some() { "编辑字典项" } else { "新增字典项" } }
                button { r#type: "button", class: "ghost", onclick: move |_| on_cancel.call(()), "关闭" }
            }
            div { class: "form-grid",
                label { "字典类型"
                    select { value: "{kind().as_str()}", disabled: existing.is_some(), onchange: move |event| kind.set(DictionaryType::parse(&event.value()).unwrap_or(DictionaryType::Region)),
                        for item in DictionaryType::ALL { option { value: "{item.as_str()}", "{dictionary_label(item)}" } }
                    }
                }
                label { "编码" input { value: "{code}", disabled: existing.is_some(), oninput: move |event| code.set(event.value()) } }
                label { "名称" input { value: "{name}", oninput: move |event| name.set(event.value()) } }
                label { "排序" input { value: "{sort_order}", oninput: move |event| sort_order.set(event.value()) } }
                label { class: "check-line", input { r#type: "checkbox", checked: active(), onchange: move |event| active.set(event.checked()) } "启用" }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
            div { class: "form-actions", button { class: "primary", disabled: busy(), "保存字典项" } }
        }
    }
}

#[component]
fn StatusTag(active: bool) -> Element {
    rsx! {
        span { class: if active { "tag green" } else { "tag" }, if active { "启用" } else { "停用" } }
    }
}

fn department_name(departments: &[DepartmentDto], id: Option<Uuid>) -> String {
    id.and_then(|id| departments.iter().find(|item| item.id == id))
        .map(|item| item.name.clone())
        .unwrap_or_else(|| "—".into())
}

fn role_names(roles: &[EmployeeRole]) -> String {
    roles
        .iter()
        .map(|role| role_label(*role))
        .collect::<Vec<_>>()
        .join("、")
}

fn role_label(role: EmployeeRole) -> &'static str {
    match role {
        EmployeeRole::Purchase => "采购",
        EmployeeRole::Sales => "销售",
        EmployeeRole::Warehouse => "仓管",
        EmployeeRole::Finance => "财务",
    }
}

fn dictionary_label(kind: DictionaryType) -> &'static str {
    match kind {
        DictionaryType::Region => "地区分类",
        DictionaryType::SettlementMethod => "结算方式",
        DictionaryType::MovementType => "收支/出入库类型",
        DictionaryType::Currency => "币种",
        DictionaryType::PriceLevel => "价格等级",
    }
}
