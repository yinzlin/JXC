use dioxus::prelude::*;
use jxc_contracts::CurrentUser;

use crate::{app::Page, inventory::InventoryPage, master_data::MasterDataPage, orders::OrdersPage};

#[component]
pub fn AppShell(
    user: CurrentUser,
    page: Page,
    notice: Option<String>,
    on_navigate: EventHandler<Page>,
    on_notice: EventHandler<String>,
    on_dismiss_notice: EventHandler<()>,
    on_logout: EventHandler<()>,
) -> Element {
    let navigation = navigation_for(&user);

    rsx! {
        div { class: "app-shell",
            aside { class: "sidebar",
                div { class: "brand", "JXC" }
                nav {
                    for (target, label, icon) in navigation {
                        button {
                            key: "{target:?}",
                            class: if page == target { "nav-item active" } else { "nav-item" },
                            onclick: move |_| on_navigate.call(target),
                            span { class: "nav-icon", "{icon}" }
                            "{label}"
                        }
                    }
                }
                div { class: "sidebar-footer", "模块化单体 · v0.1" }
            }
            main { class: "main",
                header { class: "topbar",
                    div {
                        h2 { {page_title(page)} }
                        span { class: "muted", "租户 {crate::app::short_id(user.tenant_id)}" }
                    }
                    div { class: "user-area",
                        span { class: "avatar", "{user.display_name.chars().next().unwrap_or('用')}" }
                        div {
                            strong { "{user.display_name}" }
                            small { class: "muted", "{role_label(&user.role)}" }
                        }
                        button { class: "ghost", onclick: move |_| on_logout.call(()), "退出" }
                    }
                }
                if let Some(message) = notice {
                    div { class: "alert success notice",
                        "{message}"
                        button { class: "icon-button", onclick: move |_| on_dismiss_notice.call(()), "×" }
                    }
                }
                section { class: "content",
                    match page {
                        Page::Dashboard => rsx! { Dashboard { user: user.clone() } },
                        Page::Products => rsx! { MasterDataPage { key: "{page:?}", kind: MasterKind::Products, user: user.clone(), on_notice } },
                        Page::Warehouses => rsx! { MasterDataPage { key: "{page:?}", kind: MasterKind::Warehouses, user: user.clone(), on_notice } },
                        Page::Partners => rsx! { MasterDataPage { key: "{page:?}", kind: MasterKind::Partners, user: user.clone(), on_notice } },
                        Page::PurchaseOrders => rsx! { OrdersPage { key: "{page:?}", kind: OrderKind::Purchase, user: user.clone(), on_notice } },
                        Page::SalesOrders => rsx! { OrdersPage { key: "{page:?}", kind: OrderKind::Sales, user: user.clone(), on_notice } },
                        Page::Inventory => rsx! { InventoryPage { user: user.clone(), on_notice } },
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasterKind {
    Products,
    Warehouses,
    Partners,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderKind {
    Purchase,
    Sales,
}

fn navigation_for(user: &CurrentUser) -> Vec<(Page, &'static str, &'static str)> {
    let mut items = vec![(Page::Dashboard, "工作台", "◫")];
    if user.is_admin()
        || user.can_manage_purchase()
        || user.can_manage_sales()
        || user.can_manage_inventory()
    {
        items.extend([
            (Page::Products, "商品", "▦"),
            (Page::Warehouses, "仓库", "▣"),
            (Page::Partners, "往来单位", "◎"),
        ]);
    }
    if user.can_manage_purchase() {
        items.push((Page::PurchaseOrders, "采购单", "↘"));
    }
    if user.can_manage_sales() {
        items.push((Page::SalesOrders, "销售单", "↗"));
    }
    if user.can_manage_inventory() {
        items.push((Page::Inventory, "库存", "≋"));
    }
    items
}

#[component]
pub fn Pagination(total: i64, offset: i64, limit: i64, on_change: EventHandler<i64>) -> Element {
    let page_count = ((total.max(1) + limit - 1) / limit).max(1);
    let current_page = offset / limit + 1;
    rsx! {
        div { class: "pagination",
            span { class: "muted", "第 {current_page} / {page_count} 页，共 {total} 条" }
            button {
                class: "secondary",
                disabled: offset == 0,
                onclick: move |_| on_change.call((offset - limit).max(0)),
                "上一页"
            }
            button {
                class: "secondary",
                disabled: offset + limit >= total,
                onclick: move |_| on_change.call(offset + limit),
                "下一页"
            }
        }
    }
}

fn page_title(page: Page) -> &'static str {
    match page {
        Page::Dashboard => "工作台",
        Page::Products => "商品管理",
        Page::Warehouses => "仓库管理",
        Page::Partners => "往来单位",
        Page::PurchaseOrders => "采购管理",
        Page::SalesOrders => "销售管理",
        Page::Inventory => "库存中心",
    }
}

fn role_label(role: &str) -> &'static str {
    match role {
        "admin" => "系统管理员",
        "warehouse" => "仓库操作员",
        "purchaser" => "采购角色",
        "sales" => "销售角色",
        _ => "用户",
    }
}

#[component]
fn Dashboard(user: CurrentUser) -> Element {
    rsx! {
        div { class: "hero",
            div {
                span { class: "eyebrow", "JXC FOUNDATION" }
                h1 { "你好，{user.display_name}" }
                p { "从基础资料到采购、销售和库存，所有业务操作都在统一的事务与租户边界内完成。" }
            }
            div { class: "hero-badge", "三高脚手架" }
        }
        div { class: "stat-grid",
            article { class: "stat-card", span { "01" }, h3 { "领域驱动" }, p { "聚合状态机与业务规则集中管理。" } }
            article { class: "stat-card", span { "02" }, h3 { "库存可信" }, p { "行锁、幂等、不可变台账与 Outbox。" } }
            article { class: "stat-card", span { "03" }, h3 { "租户隔离" }, p { "所有业务查询强制携带租户上下文。" } }
            article { class: "stat-card", span { "04" }, h3 { "易于扩展" }, p { "通过事件、策略端口和 JSONB 元数据扩展行业能力。" } }
        }
        if user.can_manage_inventory() {
            article { class: "panel",
                h3 { "库存操作规范" }
                p { class: "muted", "采购入库和销售出库会锁定库存余额并写入台账；盘点和纠错请使用库存调整，不要直接修改余额。" }
            }
        }
    }
}
