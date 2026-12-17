use dioxus::prelude::*;
use jxc_contracts::{
    ConfirmImportMatchRequest, CreateImportBatchRequest, CurrentUser, ImportBatchDto,
    ImportBatchReportDto, ImportConflictDto, ImportStagingRowDto,
};
use serde_json::Value;

use crate::api::ApiClient;

#[component]
pub(super) fn ImportBatchesPage(user: CurrentUser, on_notice: EventHandler<String>) -> Element {
    let admin = user.is_admin();
    let mut batches = use_signal(Vec::<ImportBatchDto>::new);
    let mut rows = use_signal(Vec::<ImportStagingRowDto>::new);
    let mut conflicts = use_signal(Vec::<ImportConflictDto>::new);
    let mut report = use_signal(|| None::<ImportBatchReportDto>);
    let mut selected = use_signal(String::new);
    let mut source_system = use_signal(String::new);
    let mut scope = use_signal(|| "master_data".to_string());
    let mut rows_json = use_signal(String::new);
    let mut rollback_reason = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut revision = use_signal(|| 0_u64);

    use_effect(move || {
        let _ = revision();
        let current = selected();
        error.set(None);
        spawn(async move {
            let api = ApiClient::new();
            match api.import_batches(None).await {
                Ok(page) => {
                    if current.trim().is_empty()
                        && let Some(first) = page.items.first()
                    {
                        selected.set(first.id.clone());
                    }
                    batches.set(page.items);
                }
                Err(message) => error.set(Some(message)),
            }
            let id = selected();
            if !id.trim().is_empty() {
                match api.import_batch_rows(&id, None).await {
                    Ok(items) => rows.set(items),
                    Err(message) => error.set(Some(message)),
                }
                match api.import_conflicts(&id).await {
                    Ok(items) => conflicts.set(items),
                    Err(message) => error.set(Some(message)),
                }
                match api.import_batch_report(&id).await {
                    Ok(value) => report.set(Some(value)),
                    Err(_) => report.set(None),
                }
            } else {
                rows.set(Vec::new());
                conflicts.set(Vec::new());
                report.set(None);
            }
        });
    });

    let mut reload = move || revision.set(revision() + 1);
    let current_id = selected();
    let current_batch = batches()
        .iter()
        .find(|batch| batch.id == current_id)
        .cloned();
    let rows_placeholder = r#"[{"source_code":"SKU-001","name":"土鸡蛋 30枚","unit":"枚","quantity":"10","unit_price":"2.5"}]"#;
    let append_id = current_id.clone();
    let match_id = current_id.clone();
    let verify_id = current_id.clone();
    let conflict_id = current_id.clone();
    let rollback_id = current_id.clone();

    rsx! {
        div { class: "panel import-batches",
            div { class: "panel-header",
                div {
                    h3 { "数据导入与映射" }
                    span { class: "muted", "原始行留存 → 映射匹配 → 冲突确认 → 核对报告 → 受控回滚" }
                }
                button { class: "ghost", disabled: busy(), onclick: move |_| reload(), "刷新" }
            }
            if admin {
                form {
                    class: "form-grid",
                    onsubmit: move |event| {
                        event.prevent_default();
                        let request = CreateImportBatchRequest {
                            source_system: source_system(),
                            scope: scope(),
                        };
                        busy.set(true);
                        error.set(None);
                        spawn(async move {
                            match ApiClient::new().create_import_batch(request).await {
                                Ok(batch) => {
                                    selected.set(batch.id);
                                    on_notice.call("导入批次已创建".to_string());
                                    revision.set(revision() + 1);
                                }
                                Err(message) => error.set(Some(message)),
                            }
                            busy.set(false);
                        });
                    },
                    label { "来源系统"
                        input { value: "{source_system}", oninput: move |event| source_system.set(event.value()) }
                    }
                    label { "导入范围"
                        select { value: "{scope}", oninput: move |event| scope.set(event.value()),
                            option { value: "master_data", "主数据" }
                            option { value: "opening", "期初余额" }
                            option { value: "history_archive", "历史单据只读归档" }
                            option { value: "running_bills", "运行中单据" }
                        }
                    }
                    div { class: "span-2 form-actions",
                        button { class: "primary", disabled: busy(), "创建导入批次" }
                    }
                }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }

            div { class: "table-wrap", table {
                thead { tr { th { "来源系统" } th { "范围" } th { "状态" } th { "行/匹配/冲突" } th { "创建时间" } } }
                tbody {
                    for batch in batches() {
                        tr { key: "{batch.id}",
                            td { "{batch.source_system}" }
                            td { "{batch.scope}" }
                            td { "{batch.status}" }
                            td { "{batch.total_rows} / {batch.matched_rows} / {batch.conflict_rows}" }
                            td { "{batch.created_at}" }
                            td {
                                button {
                                    class: "ghost",
                                    onclick: move |_| selected.set(batch.id.clone()),
                                    "选择"
                                }
                            }
                        }
                    }
                }
            } }

            if !current_id.is_empty() {
                h4 { "原始行（JSON 数组）" }
                textarea {
                    class: "span-2",
                    rows: "6",
                    value: "{rows_json}",
                    placeholder: rows_placeholder,
                    oninput: move |event| rows_json.set(event.value()),
                }
                if admin {
                    div { class: "form-actions",
                        button {
                            class: "primary", disabled: busy(),
                            onclick: move |_| {
                                let id = append_id.clone();
                                let parsed: Result<Vec<Value>, _> = serde_json::from_str(&rows_json());
                                match parsed {
                                    Ok(values) => {
                                        busy.set(true);
                                        error.set(None);
                                        spawn(async move {
                                            match ApiClient::new().append_import_rows(&id, values).await {
                                                Ok(_) => { on_notice.call("原始行已暂存".to_string()); revision.set(revision() + 1); }
                                                Err(message) => error.set(Some(message)),
                                            }
                                            busy.set(false);
                                        });
                                    }
                                    Err(message) => error.set(Some(format!("JSON 格式错误：{message}"))),
                                }
                            },
                            "暂存原始行"
                        }
                        button {
                            class: "primary", disabled: busy(),
                            onclick: move |_| {
                                let id = match_id.clone();
                                busy.set(true);
                                error.set(None);
                                spawn(async move {
                                    match ApiClient::new().run_import_matching(&id).await {
                                        Ok(_) => { on_notice.call("匹配完成".to_string()); revision.set(revision() + 1); }
                                        Err(message) => error.set(Some(message)),
                                    }
                                    busy.set(false);
                                });
                            },
                            "运行映射匹配"
                        }
                        button {
                            class: "primary", disabled: busy(),
                            onclick: move |_| {
                                let id = verify_id.clone();
                                busy.set(true);
                                error.set(None);
                                spawn(async move {
                                    match ApiClient::new().verify_import_batch(&id).await {
                                        Ok(value) => { report.set(Some(value)); on_notice.call("核对完成".to_string()); revision.set(revision() + 1); }
                                        Err(message) => error.set(Some(message)),
                                    }
                                    busy.set(false);
                                });
                            },
                            "核对并生成报告"
                        }
                    }
                }

                h4 { "暂存行" }
                div { class: "table-wrap", table {
                    thead { tr { th { "行号" } th { "状态" } th { "原始 JSON" } th { "目标/匹配分" } th { "错误" } } }
                    tbody {
                        for row in rows() {
                            tr { key: "{row.id}",
                                td { "{row.row_no}" }
                                td { "{row.row_status}" }
                                td { "{row.raw_json.to_string()}" }
                                td {
                                    div { "{row.target_sku_id.clone().unwrap_or_default()}" }
                                    div { class: "muted", "{row.match_score.clone().unwrap_or_default()}" }
                                }
                                td { "{row.error_message.clone().unwrap_or_default()}" }
                            }
                        }
                    }
                } }

                h4 { "人工确认队列" }
                for conflict in conflicts() {
                    ConflictConfirmation {
                        key: "{conflict.row.id}",
                        conflict,
                        batch_id: conflict_id.clone(),
                        admin,
                        on_done: reload,
                    }
                }
                if conflicts().is_empty() { div { class: "empty", "暂无待确认冲突。" } }

                if let Some(value) = report() {
                    h4 { "导入报告" }
                    div { class: "report-grid",
                        div { "覆盖率：{value.sku_coverage}" }
                        div { "数量平衡：{value.quantity_balanced}" }
                        div { "金额平衡：{value.amount_balanced}" }
                        div { "单据条数：{value.document_count_balanced}" }
                        for note in value.notes { div { class: "muted", "{note}" } }
                    }
                }

                if admin && current_batch.as_ref().is_some_and(|batch| batch.status != "done") {
                    div { class: "form-actions",
                        input { value: "{rollback_reason}", placeholder: "回滚原因", oninput: move |event| rollback_reason.set(event.value()) }
                        button {
                            class: "ghost", disabled: busy() || rollback_reason().trim().is_empty(),
                            onclick: move |_| {
                                let id = rollback_id.clone();
                                let reason = rollback_reason();
                                busy.set(true);
                                error.set(None);
                                spawn(async move {
                                    match ApiClient::new().rollback_import_batch(&id, reason).await {
                                        Ok(_) => { on_notice.call("批次已回滚".to_string()); revision.set(revision() + 1); }
                                        Err(message) => error.set(Some(message)),
                                    }
                                    busy.set(false);
                                });
                            },
                            "整批回滚"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ConflictConfirmation(
    conflict: ImportConflictDto,
    batch_id: String,
    admin: bool,
    on_done: EventHandler<()>,
) -> Element {
    let row_id = conflict.row.id.clone();
    let mut entity_type = use_signal(|| "sku".to_string());
    let mut target_id = use_signal(String::new);
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    rsx! {
        div { class: "panel nested",
            div { "第 {conflict.row.row_no} 行：{conflict.reason}" }
            div { class: "table-wrap", table {
                thead { tr { th { "候选" } th { "规格" } th { "单位" } th { "评分" } } }
                tbody {
                    for candidate in conflict.candidates.iter().cloned() {
                        tr { key: "{candidate.target_id}",
                            td { "{candidate.name}" }
                            td { "{candidate.spec}" }
                            td { "{candidate.unit_name}" }
                            td {
                                button {
                                    class: "ghost",
                                    onclick: move |_| target_id.set(candidate.target_id.clone()),
                                    "{candidate.score}"
                                }
                            }
                        }
                    }
                }
            } }
            if admin {
                div { class: "form-grid",
                    label { "实体类型"
                        select { value: "{entity_type}", oninput: move |event| entity_type.set(event.value()),
                            option { value: "sku", "SKU" }
                            option { value: "goods", "物料" }
                            option { value: "partner", "往来单位" }
                            option { value: "warehouse", "仓库" }
                        }
                    }
                    label { "目标 ID" input { value: "{target_id}", oninput: move |event| target_id.set(event.value()) } }
                    label { "确认原因" input { value: "{reason}", oninput: move |event| reason.set(event.value()) } }
                    div { class: "form-actions",
                        button {
                            class: "primary", disabled: busy() || target_id().trim().is_empty() || reason().trim().is_empty(),
                            onclick: move |_| {
                                let batch = batch_id.clone();
                                let row = row_id.clone();
                                let request = ConfirmImportMatchRequest {
                                    entity_type: entity_type(),
                                    target_id: target_id(),
                                    reason: reason(),
                                };
                                busy.set(true);
                                error.set(None);
                                spawn(async move {
                                    match ApiClient::new().confirm_import_match(&batch, &row, request).await {
                                        Ok(_) => on_done.call(()),
                                        Err(message) => error.set(Some(message)),
                                    }
                                    busy.set(false);
                                });
                            },
                            "确认映射"
                        }
                    }
                }
            }
            if let Some(message) = error() { div { class: "alert error", "{message}" } }
        }
    }
}
