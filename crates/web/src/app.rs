use dioxus::prelude::*;
use jxc_contracts::CurrentUser;
use uuid::Uuid;

use crate::{api::ApiClient, layout::AppShell};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Dashboard,
    Products,
    GoodsSkus,
    Warehouses,
    Partners,
    ProductLinks,
    ScalePlu,
    PriceStrategies,
    MasterDataAudits,
    PurchaseOrders,
    SalesOrders,
    Inventory,
    Notifications,
    StockBills,
    Opening,
    Foundation,
    FoodExtension,
    Security,
}

#[component]
pub fn App() -> Element {
    let mut user = use_signal(|| None::<CurrentUser>);
    let mut checking = use_signal(|| true);
    let mut page = use_signal(|| Page::Dashboard);
    let mut refresh_token = use_signal(|| 0_u64);
    let mut notice = use_signal(|| None::<String>);
    // 全局时区偏移（小时），默认 +8 北京时间
    let mut timezone_offset = use_signal(|| 8_i64);

    use_effect(move || {
        spawn(async move {
            let api = ApiClient::new();
            // 先获取当前用户
            match api.me().await {
                Ok(current_user) => user.set(Some(current_user)),
                Err(_) => user.set(None),
            }
            // 再获取系统时区设置
            if let Ok(settings) = api.settings().await {
                if let Some(tz_setting) =
                    settings.iter().find(|s| s.setting_key == "system.timezone")
                {
                    if let Some(tz_str) = tz_setting.value.as_str() {
                        let offset = match tz_str {
                            "Asia/Shanghai" | "UTC+8" | "Asia/Chongqing" => 8,
                            "UTC+9" | "Asia/Tokyo" => 9,
                            "UTC+0" | "UTC" => 0,
                            "UTC-5" | "America/New_York" => -5,
                            _ => 8,
                        };
                        timezone_offset.set(offset);
                    }
                }
            }
            checking.set(false);
        });
    });

    // 提供全局时区偏移给子组件
    use_context_provider(|| timezone_offset);

    let navigate = move |target| page.set(target);
    let refresh = move || refresh_token.set(refresh_token() + 1);
    let show_notice = move |message: String| {
        if message.trim().is_empty() {
            notice.set(None);
        } else {
            notice.set(Some(message));
        }
    };

    rsx! {
        style { {include_str!("styles.css")} }
        if checking() {
            div { class: "centered", "正在加载 JXC…" }
        } else if let Some(current_user) = user() {
            AppShell {
                user: current_user.clone(),
                page: page(),
                notice: notice(),
                refresh_token: refresh_token(),
                on_navigate: navigate,
                on_refresh: refresh,
                on_notice: show_notice,
                on_dismiss_notice: move || notice.set(None),
                on_logout: move || {
                    spawn(async move {
                        if let Err(error) = ApiClient::new().logout().await {
                            notice.set(Some(error));
                            return;
                        }
                        user.set(None);
                        page.set(Page::Dashboard);
                    });
                },
                on_password_changed: move || {
                    user.set(None);
                    page.set(Page::Dashboard);
                    notice.set(Some("密码已修改，所有会话已退出，请使用新密码登录。".into()));
                },
            }
        } else {
            LoginPage { on_success: move |current_user| user.set(Some(current_user)) }
        }
    }
}

#[component]
fn LoginPage(on_success: EventHandler<CurrentUser>) -> Element {
    let mut username = use_signal(|| "admin".to_string());
    let mut password = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);

    let submit = move |event: dioxus::prelude::Event<dioxus::prelude::FormData>| {
        event.prevent_default();
        if busy() {
            return;
        }
        let username = username();
        let password = password();
        busy.set(true);
        error.set(None);
        spawn(async move {
            match ApiClient::new().login(username, password).await {
                Ok(current_user) => on_success.call(current_user),
                Err(message) => error.set(Some(message)),
            }
            busy.set(false);
        });
    };

    rsx! {
        main { class: "login-page",
            section { class: "login-card",
                div { class: "brand-mark", "JXC" }
                span { class: "eyebrow", "进 · 销 · 存" }
                h1 { "进销存工作台" }
                p { class: "muted", "一笔入账、一笔出账，库存与台账始终对齐。" }
                form { onsubmit: submit,
                    label { "用户名"
                        input {
                            value: "{username}",
                            autocomplete: "username",
                            oninput: move |event| username.set(event.value()),
                        }
                    }
                    label { "密码"
                        input {
                            r#type: "password",
                            value: "{password}",
                            autocomplete: "current-password",
                            oninput: move |event| password.set(event.value()),
                        }
                    }
                    if let Some(message) = error() {
                        div { class: "alert error", "{message}" }
                    }
                    button { class: "primary full", disabled: busy(), if busy() { "登录中…" } else { "登录" } }
                }
                small { class: "muted", "首次登录后请在“安全设置”中修改初始密码。" }
            }
        }
    }
}

pub fn short_id(id: Uuid) -> String {
    id.simple().to_string()[..8].to_owned()
}
