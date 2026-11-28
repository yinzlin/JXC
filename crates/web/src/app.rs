use dioxus::prelude::*;
use jxc_contracts::CurrentUser;
use uuid::Uuid;

use crate::{api::ApiClient, layout::AppShell};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Dashboard,
    Products,
    Warehouses,
    Partners,
    PurchaseOrders,
    SalesOrders,
    Inventory,
}

#[component]
pub fn App() -> Element {
    let mut user = use_signal(|| None::<CurrentUser>);
    let mut checking = use_signal(|| true);
    let mut page = use_signal(|| Page::Dashboard);
    let mut notice = use_signal(|| None::<String>);

    use_effect(move || {
        spawn(async move {
            match ApiClient::new().me().await {
                Ok(current_user) => user.set(Some(current_user)),
                Err(_) => user.set(None),
            }
            checking.set(false);
        });
    });

    let navigate = move |target| page.set(target);
    let show_notice = move |message| notice.set(Some(message));

    rsx! {
        style { {include_str!("styles.css")} }
        if checking() {
            div { class: "centered", "正在加载 JXC…" }
        } else if let Some(current_user) = user() {
            AppShell {
                user: current_user.clone(),
                page: page(),
                notice: notice(),
                on_navigate: navigate,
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
            }
        } else {
            LoginPage { on_success: move |current_user| user.set(Some(current_user)) }
        }
    }
}

#[component]
fn LoginPage(on_success: EventHandler<CurrentUser>) -> Element {
    let mut username = use_signal(|| "admin".to_string());
    let mut password = use_signal(|| "admin12345".to_string());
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
                h1 { "进销存工作台" }
                p { class: "muted", "安全、清晰的库存业务起点" }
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
                small { class: "muted", "开发默认账号：admin / admin12345" }
            }
        }
    }
}

pub fn short_id(id: Uuid) -> String {
    id.simple().to_string()[..8].to_owned()
}
