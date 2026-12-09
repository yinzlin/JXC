use dioxus::prelude::*;
use jxc_contracts::*;
use uuid::Uuid;

use crate::{api::ApiClient, layout::Pagination};

#[component]
pub fn NotificationsPage(
    user: CurrentUser,
    on_notice: EventHandler<String>,
    mut unread_alerts: Signal<i64>,
) -> Element {
    let mut alerts = use_signal(Vec::<ExpiryAlertDto>::new);
    let mut total = use_signal(|| 0_i64);
    let mut offset = use_signal(|| 0_i64);
    let mut status = use_signal(|| "open".to_string());
    let mut revision = use_signal(|| 0_u64);
    let mut loading = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let mut summary = use_signal(|| ExpiryAlertSummaryDto {
        unread: 0,
        expired_unread: 0,
        expiring_unread: 0,
    });
    let mut handling = use_signal(|| None::<(Uuid, String)>);
    let tz_offset = use_context::<Signal<i64>>();
    let page_size = 20_i64;

    use_effect(move || {
        let _ = revision();
        let current_status = status();
        let current_offset = offset();
        loading.set(true);
        error.set(None);
        spawn(async move {
            let api = ApiClient::new();
            match api
                .expiry_alerts(Some(&current_status), page_size, current_offset)
                .await
            {
                Ok(page) => {
                    total.set(page.total);
                    alerts.set(page.items);
                }
                Err(message) => error.set(Some(message)),
            }
            if let Ok(value) = api.expiry_alert_summary().await {
                unread_alerts.set(value.unread);
                summary.set(value);
            }
            loading.set(false);
        });
    });

    let mark_all_read = move |_| {
        spawn(async move {
            match ApiClient::new().mark_all_expiry_alerts_read().await {
                Ok(_) => {
                    unread_alerts.set(0);
                    revision.set(revision() + 1);
                    on_notice.call("当前可见仓库的预警已全部标记为已读".into());
                }
                Err(message) => on_notice.call(message),
            }
        });
    };

    let scan_now = move |_| {
        spawn(async move {
            match ApiClient::new().scan_expiry_alerts().await {
                Ok(result) => {
                    revision.set(revision() + 1);
                    on_notice.call(format!("扫描完成，新增或升级 {result} 条提醒"));
                }
                Err(message) => on_notice.call(message),
            }
        });
    };

    rsx! {
        div { class: "panel-header notification-header",
            div {
                h3 { "效期通知中心" }
                span { class: "muted", "按仓库读取权限过滤；同一批次只保留一条预警，过期升级会再次提醒" }
            }
            div { class: "toolbar",
                button { class: "ghost", onclick: mark_all_read, "全部已读" }
                if user.is_admin() {
                    button { class: "ghost", onclick: scan_now, "立即扫描" }
                }
            }
        }
        div { class: "alert-summary-grid",
            div { class: "summary-card", strong { "{summary().unread}" }, span { "未读提醒" } }
            div { class: "summary-card danger", strong { "{summary().expired_unread}" }, span { "已过期未读" } }
            div { class: "summary-card warning", strong { "{summary().expiring_unread}" }, span { "临期未读" } }
        }
        div { class: "tabs",
            for (value, label) in [("open", "待处理"), ("handled", "已处理"), ("resolved", "已解除")] {
                button {
                    class: if status() == value { "tab active" } else { "tab" },
                    onclick: move |_| { status.set(value.into()); offset.set(0); },
                    "{label}"
                }
            }
        }
        if let Some(message) = error() { div { class: "alert error", "{message}" } }
        if loading() {
            div { class: "loading", "正在加载效期预警…" }
        } else if alerts().is_empty() {
            div { class: "empty", "当前状态下没有效期预警。" }
        } else {
            div { class: "alert-list",
                for alert in alerts() {
                    ExpiryAlertCard {
                        key: "{alert.id}",
                        alert: alert.clone(),
                        can_handle: user.can_manage_inventory(),
                        tz_offset: tz_offset(),
                        handling: handling(),
                        on_read: move |id: Uuid| {
                            spawn(async move {
                                if ApiClient::new().mark_expiry_alert_read(id).await.is_ok() {
                                    if let Ok(value) = ApiClient::new().expiry_alert_summary().await {
                                        unread_alerts.set(value.unread);
                                        summary.set(value);
                                    }
                                    revision.set(revision() + 1);
                                }
                            });
                        },
                        on_handle: move |(id, remark): (Uuid, String)| {
                            handling.set(Some((id, remark.clone())));
                            spawn(async move {
                                let result = ApiClient::new().handle_expiry_alert(id, remark).await;
                                handling.set(None);
                                match result {
                                    Ok(_) => {
                                        revision.set(revision() + 1);
                                        on_notice.call("预警处理结果已保存并审计".into());
                                    }
                                    Err(message) => on_notice.call(message),
                                }
                            });
                        },
                    }
                }
            }
            Pagination {
                total: total(), limit: page_size, offset: offset(),
                on_change: move |next| offset.set(next),
            }
        }
        if user.is_admin() {
            WebhookSettings { on_notice }
        }
    }
}

#[component]
fn ExpiryAlertCard(
    alert: ExpiryAlertDto,
    can_handle: bool,
    tz_offset: i64,
    handling: Option<(Uuid, String)>,
    on_read: EventHandler<Uuid>,
    on_handle: EventHandler<(Uuid, String)>,
) -> Element {
    let mut remark = use_signal(String::new);
    let mut show_form = use_signal(|| false);
    let busy = handling.as_ref().is_some_and(|(id, _)| *id == alert.id);
    let expired = alert.alert_type == "expired";
    let title = if expired { "已过期" } else { "临期" };
    let days = if alert.days_remaining < 0 {
        format!("已过期 {} 天", -alert.days_remaining)
    } else if alert.days_remaining == 0 {
        "今天到期".to_string()
    } else {
        format!("剩余 {} 天", alert.days_remaining)
    };
    let occurred = (alert.last_alert_at + chrono::Duration::hours(tz_offset))
        .format("%Y-%m-%d %H:%M")
        .to_string();
    let batch = if alert.batch_no.is_empty() {
        "无批次".to_string()
    } else {
        alert.batch_no.clone()
    };
    let read = alert.unread;
    let resolved_text = alert.resolved_at.map(|resolved| {
        (resolved + chrono::Duration::hours(tz_offset))
            .format("%Y-%m-%d %H:%M")
            .to_string()
    });
    rsx! {
        article { class: if read { "expiry-alert-card unread" } else { "expiry-alert-card" },
            div { class: "alert-card-main",
                div { class: "alert-card-title",
                    span { class: if expired { "tag red" } else { "tag amber" }, "{title}" }
                    strong { "{alert.sku_name}" }
                    span { class: "muted", "{alert.sku_code}" }
                    if read { span { class: "unread-dot", title: "未读" } }
                }
                div { class: "alert-card-meta",
                    span { "批次：{batch}" }
                    span { "效期：{alert.expire_date}" }
                    span { "{days}" }
                    span { "账面 / 可用：{alert.quantity} / {alert.available_quantity}" }
                    span { "提醒批次：第 {alert.generation} 次" }
                    span { "最近提醒：{occurred}" }
                }
                if let Some(handler) = &alert.handled_by_name {
                    div { class: "alert-handle-result",
                        strong { "处理记录：" }
                        "{handler} · {alert.handle_remark.clone().unwrap_or_default()}"
                    }
                }
                if let Some(resolved_text) = resolved_text {
                    div { class: "muted", "库存已清零或脱离预警范围，于 {resolved_text} 自动解除" }
                }
            }
            div { class: "alert-card-actions",
                if alert.unread {
                    button { class: "ghost", onclick: move |_| on_read.call(alert.id), "标为已读" }
                }
                if can_handle && alert.status == "open" {
                    button {
                        class: "primary",
                        disabled: busy,
                        onclick: move |_| show_form.set(!show_form()),
                        if show_form() { "收起" } else { "处理" }
                    }
                }
            }
            if show_form() && alert.status == "open" {
                form {
                    class: "expiry-handle-form",
                    onsubmit: move |event| {
                        event.prevent_default();
                        let value = remark().trim().to_string();
                        if value.is_empty() { return; }
                        on_handle.call((alert.id, value));
                        show_form.set(false);
                        remark.set(String::new());
                    },
                    label { "处理说明（必填，≤500 字）"
                        textarea {
                            value: "{remark}", maxlength: 500,
                            placeholder: "例如：已通知门店优先使用，或已安排销毁",
                            oninput: move |event| remark.set(event.value()),
                        }
                    }
                    div { class: "form-actions",
                        button { class: "primary", disabled: busy || remark().trim().is_empty(), "保存处理结果" }
                        button { r#type: "button", class: "ghost", onclick: move |_| show_form.set(false), "取消" }
                    }
                }
            }
        }
    }
}

#[component]
fn WebhookSettings(on_notice: EventHandler<String>) -> Element {
    let mut config = use_signal(|| None::<ExpiryWebhookConfigDto>);
    let mut enabled = use_signal(|| false);
    let mut url = use_signal(String::new);
    let mut secret = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut loaded = use_signal(|| false);

    use_effect(move || {
        if loaded() {
            return;
        }
        loaded.set(true);
        spawn(async move {
            if let Ok(value) = ApiClient::new().expiry_webhook_config().await {
                enabled.set(value.enabled);
                url.set(value.endpoint_url.clone());
                config.set(Some(value));
            }
        });
    });

    rsx! {
        details { class: "panel webhook-settings",
            summary { "Webhook 主动推送（管理员）" }
            p { class: "muted", "事件经 Outbox 至少一次投递。请求体使用 HMAC-SHA256 签名，签名原文为 timestamp.event_id.body；接收方应按事件 ID 幂等处理。留空密钥表示保留原密钥。HTTP 可用于本机或内网企业网关；仅应填写管理员信任的接收地址，不要指向不受信任的内网服务。" }
            form {
                onsubmit: move |event| {
                    event.prevent_default();
                    busy.set(true);
                    let request = SaveExpiryWebhookConfigRequest {
                        enabled: enabled(), endpoint_url: url(),
                        signing_secret: if secret().trim().is_empty() { None } else { Some(secret()) },
                    };
                    spawn(async move {
                        match ApiClient::new().save_expiry_webhook_config(request).await {
                            Ok(value) => {
                                config.set(Some(value));
                                secret.set(String::new());
                                on_notice.call("Webhook 配置已保存".into());
                            }
                            Err(message) => on_notice.call(message),
                        }
                        busy.set(false);
                    });
                },
                label { class: "checkbox-line",
                    input { r#type: "checkbox", checked: enabled(), onchange: move |event| enabled.set(event.checked()) }
                    "启用效期预警 Webhook"
                }
                label { "HTTPS / HTTP 接收地址"
                    input { value: "{url}", placeholder: "https://example.com/hooks/jxc", oninput: move |event| url.set(event.value()) }
                }
                label { "签名密钥"
                    input {
                        r#type: "password", value: "{secret}", autocomplete: "new-password",
                        placeholder: if config.as_ref().is_some_and(|item| item.has_signing_secret) { "已配置；留空保持不变" } else { "至少 16 个字符" },
                        oninput: move |event| secret.set(event.value()),
                    }
                }
                div { class: "form-actions", button { class: "primary", disabled: busy(), "保存 Webhook" } }
            }
        }
    }
}
