use std::collections::HashSet;

use dioxus::prelude::*;
use jxc_contracts::{CategoryDto, CompanyDto, CurrentUser};
use uuid::Uuid;

use crate::{
    api::ApiClient,
    app::Page,
    attribute_ui::AttributeDefinitionsPage,
    boms_ui::BomsPage,
    catalog_ui::{
        CategoryEditor, adjacent_category, category_children, category_kind, visible_categories,
    },
    food_ui::FoodExtensionPage,
    foundation_ui::FoundationPage,
    goods_ui::GoodsPage,
    import_batches_ui::ImportBatchesPage,
    inventory::InventoryPage,
    master_data::MasterDataPage,
    master_data_audit_ui::MasterDataAuditPage,
    month_end_closings_ui::MonthEndClosingsPage,
    notifications::NotificationsPage,
    opening_ui::OpeningPage,
    orders::OrdersPage,
    price_lists_ui::PriceListsPage,
    price_strategy_ui::PriceStrategyPage,
    product_links_ui::{ProductLinksPage, ScalePluPage},
    serial_numbers_ui::SerialNumbersPage,
    stock_bills_ui::StockBillsPage,
};

#[cfg(target_arch = "wasm32")]
async fn sleep_60_seconds() {
    gloo_timers::future::sleep(std::time::Duration::from_secs(60)).await;
}

#[cfg(not(target_arch = "wasm32"))]
async fn sleep_60_seconds() {
    // Native web tests do not run a real browser event loop. Yield once and
    // return; wasm builds use the actual timer above.
    futures_util::future::ready(()).await;
}

#[component]
pub fn AppShell(
    user: CurrentUser,
    page: Page,
    notice: Option<String>,
    refresh_token: u64,
    on_navigate: EventHandler<Page>,
    on_refresh: EventHandler<()>,
    on_notice: EventHandler<String>,
    on_dismiss_notice: EventHandler<()>,
    on_logout: EventHandler<()>,
    on_password_changed: EventHandler<()>,
) -> Element {
    let groups = navigation_groups(&user);
    // 登录后侧边栏分组默认全部收缩；点击子项或分组标题时再展开对应分组。
    let initial_expanded: HashSet<String> = HashSet::new();
    let mut expanded_groups = use_signal(move || initial_expanded);
    let mut sidebar_collapsed = use_signal(|| false);
    let mut flyout_group = use_signal(|| None::<String>);
    let mut context_menu = use_signal(|| None::<ContextMenuState>);
    let mut expanded_resources = use_signal(|| {
        HashSet::from([
            MasterKind::Products,
            MasterKind::Warehouses,
            MasterKind::Partners,
        ])
    });
    let mut expanded_categories = use_signal(HashSet::<Uuid>::new);
    let mut category_filters = use_signal(CategoryFilters::default);
    let catalog_revision = use_signal(|| 0_u64);
    let mut catalogs = use_signal(SidebarCatalogs::default);
    let mut catalog_error = use_signal(|| None::<String>);
    let mut editing_category = use_signal(|| None::<CategoryEditState>);
    let mut deleting_category = use_signal(|| None::<(MasterKind, CategoryDto)>);
    let mut delete_busy = use_signal(|| false);
    let mut company_title = use_signal(|| "JXC".to_string());
    let mut unread_alerts = use_signal(|| 0_i64);

    use_effect(move || {
        spawn(async move {
            loop {
                if let Ok(summary) = ApiClient::new().expiry_alert_summary().await {
                    unread_alerts.set(summary.unread);
                }
                sleep_60_seconds().await;
            }
        });
    });

    use_effect(move || {
        spawn(async move {
            if let Ok(company) = ApiClient::new().company().await {
                company_title.set(
                    company_display_name(company.short_name.as_deref(), &company.name).to_owned(),
                );
            }
        });
    });

    use_effect(move || {
        let _ = catalog_revision();
        spawn(async move {
            let api = ApiClient::new();
            let mut next = SidebarCatalogs::default();
            let mut failures = Vec::new();
            for (kind, label) in [
                (MasterKind::Products, "商品"),
                (MasterKind::Warehouses, "仓库"),
                (MasterKind::Partners, "往来单位"),
            ] {
                match api.categories(category_kind(kind)).await {
                    Ok(items) => next.set(kind, items),
                    Err(message) => failures.push(format!("{label}分类：{message}")),
                }
            }
            catalogs.set(next);
            catalog_error.set((!failures.is_empty()).then(|| failures.join("；")));
        });
    });

    let category_saved = move |message: String| {
        editing_category.set(None);
        bump_revision(catalog_revision);
        on_notice.call(message);
    };
    let confirm_delete = move |_| {
        let Some((kind, category)) = deleting_category() else {
            return;
        };
        if delete_busy() {
            return;
        }
        delete_busy.set(true);
        spawn(async move {
            match ApiClient::new()
                .delete_category(category_kind(kind), category.id)
                .await
            {
                Ok(()) => {
                    let mut filters = category_filters();
                    if filters.get(kind).0 == Some(category.id) {
                        let include_descendants = filters.get(kind).1;
                        filters.set(kind, None, include_descendants);
                        category_filters.set(filters);
                    }
                    deleting_category.set(None);
                    catalog_error.set(None);
                    bump_revision(catalog_revision);
                    on_notice.call("分类已删除".into());
                }
                Err(message) => catalog_error.set(Some(message)),
            }
            delete_busy.set(false);
        });
    };
    let shell_class = if sidebar_collapsed() {
        "app-shell sidebar-collapsed"
    } else {
        "app-shell"
    };

    rsx! {
        div {
            class: shell_class,
            onclick: move |_| {
                context_menu.set(None);
                flyout_group.set(None);
            },
            aside {
                class: "sidebar",
                onmouseleave: move |_| {
                    if sidebar_collapsed() {
                        flyout_group.set(None);
                    }
                },
                div { class: "sidebar-header",
                    div { class: "sidebar-identity",
                        div { class: "brand", title: "{company_title}", "{company_title}" }
                        div { class: "sidebar-user",
                            span { class: "avatar", "{user.display_name.chars().next().unwrap_or('用')}" }
                            span { class: "sidebar-user-name",
                                title: "{user.display_name} · {role_label(&user.role)}",
                                "{user.display_name} · {role_label(&user.role)}"
                            }
                            button {
                                class: "sidebar-logout",
                                title: "退出登录",
                                onclick: move |event| {
                                    event.stop_propagation();
                                    on_logout.call(());
                                },
                                "退出"
                            }
                        }
                    }
                    button {
                        class: "sidebar-toggle",
                        title: if sidebar_collapsed() { "展开导航栏" } else { "收起导航栏" },
                        onclick: move |_| {
                            sidebar_collapsed.set(!sidebar_collapsed());
                            flyout_group.set(None);
                            context_menu.set(None);
                        },
                        if sidebar_collapsed() { "»" } else { "«" }
                    }
                }
                nav {
                    class: "sidebar-nav",
                    role: "tree",
                    oncontextmenu: move |event| {
                        open_context_menu(event, ContextTarget::Background, context_menu)
                    },
                    button {
                        class: if page == Page::Dashboard { "nav-item active" } else { "nav-item" },
                        title: "工作台",
                        onclick: move |_| {
                            on_navigate.call(Page::Dashboard);
                            context_menu.set(None);
                        },
                        span { class: "nav-icon", "◫" }
                        span { class: "nav-label", "工作台" }
                    }
                    for (group_id, group) in groups
                        .clone()
                        .into_iter()
                        .map(|group| (group.id, group))
                    {
                        div {
                            key: "{group.id}",
                            class: "nav-group",
                            onkeydown: move |event| {
                                if event.key() == Key::Escape {
                                    flyout_group.set(None);
                                    context_menu.set(None);
                                }
                            },
                            button {
                                class: if group.items.iter().any(|item| item.page == page) { "nav-item nav-group-item active-group" } else { "nav-item nav-group-item" },
                                title: "{group.label}",
                                onmouseenter: move |_| {
                                    if sidebar_collapsed() {
                                        flyout_group.set(Some(group_id.to_string()));
                                        context_menu.set(None);
                                    }
                                },
                                onfocus: move |_| {
                                    if sidebar_collapsed() {
                                        flyout_group.set(Some(group_id.to_string()));
                                    }
                                },
                                onclick: move |event| {
                                    event.stop_propagation();
                                    if sidebar_collapsed() {
                                        let next = if flyout_group().as_deref() == Some(group_id) {
                                            None
                                        } else {
                                            Some(group_id.to_string())
                                        };
                                        flyout_group.set(next);
                                    } else {
                                        toggle_group(group_id, expanded_groups);
                                    }
                                    context_menu.set(None);
                                },
                                oncontextmenu: {
                                    let target = ContextTarget::Group(group.id.to_string());
                                    move |event| {
                                        open_context_menu(event, target.clone(), context_menu)
                                    }
                                },
                                span { class: "nav-expander", if !sidebar_collapsed() && expanded_groups().contains(group.id) { "▾" } else { "▸" } }
                                span { class: "nav-icon", "{group.icon}" }
                                span { class: "nav-label", "{group.label}" }
                            }
                            if (sidebar_collapsed() && flyout_group().as_deref() == Some(group_id))
                                || (!sidebar_collapsed() && expanded_groups().contains(group.id))
                            {
                                div {
                                    class: if sidebar_collapsed() && flyout_group().as_deref() == Some(group_id) { "nav-flyout" } else { "nav-children" },
                                    if sidebar_collapsed() && flyout_group().as_deref() == Some(group_id) {
                                        div { class: "nav-flyout-title",
                                            span { class: "nav-icon", "{group.icon}" }
                                            span { "{group.label}" }
                                        }
                                    }
                                    if group.id == "master-data" {
                                        for (item, kind) in group.items.iter().filter_map(|item| master_kind(item.page).map(|kind| (*item, kind))) {
                                            div { key: "resource-{kind:?}", class: "nav-resource",
                                                oncontextmenu: {
                                                    let target = ContextTarget::Resource(kind);
                                                    move |event| open_context_menu(event, target.clone(), context_menu)
                                                },
                                                div { class: "nav-resource-row",
                                                    button {
                                                        class: if page == item.page { "nav-item nav-child nav-resource-item active" } else { "nav-item nav-child nav-resource-item" },
                                                        title: "{item.label}",
                                                        onclick: move |_| {
                                                            let mut resources = expanded_resources();
                                                            resources.insert(kind);
                                                            expanded_resources.set(resources);
                                                            on_navigate.call(item.page);
                                                            context_menu.set(None);
                                                        },
                                                        span { class: "nav-icon", "{item.icon}" }
                                                        span { class: "nav-label", "{item.label}" }
                                                    }
                                                    button {
                                                        class: "tree-toggle",
                                                        title: if expanded_resources().contains(&kind) { "折叠分类" } else { "展开分类" },
                                                        onclick: move |event| {
                                                            event.stop_propagation();
                                                            let mut resources = expanded_resources();
                                                            if resources.contains(&kind) { resources.remove(&kind); } else { resources.insert(kind); }
                                                            expanded_resources.set(resources);
                                                        },
                                                        if expanded_resources().contains(&kind) { "▾" } else { "▸" }
                                                    }
                                                }
                                                if expanded_resources().contains(&kind) {
                                                    div { class: "resource-tree",
                                                        for (category, depth) in visible_categories(catalogs().for_kind(kind), &expanded_categories()) {
                                                            div {
                                                                key: "category-{category.id}",
                                                                class: if category_filters().get(kind).0 == Some(category.id) { "explorer-row selected" } else { "explorer-row" },
                                                                style: "--depth: {depth}",
                                                                oncontextmenu: {
                                                                    let target = ContextTarget::Category(kind, category.clone());
                                                                    move |event| open_context_menu(event, target.clone(), context_menu)
                                                                },
                                                                if !category_children(catalogs().for_kind(kind), Some(category.id)).is_empty() {
                                                                    button {
                                                                        class: "tree-toggle",
                                                                        title: if expanded_categories().contains(&category.id) { "折叠子分类" } else { "展开子分类" },
                                                                        onclick: move |event| {
                                                                            event.stop_propagation();
                                                                            let mut nodes = expanded_categories();
                                                                            if nodes.contains(&category.id) { nodes.remove(&category.id); } else { nodes.insert(category.id); }
                                                                            expanded_categories.set(nodes);
                                                                        },
                                                                        if expanded_categories().contains(&category.id) { "▾" } else { "▸" }
                                                                    }
                                                                } else {
                                                                    span { class: "tree-toggle placeholder" }
                                                                }
                                                                button {
                                                                    class: "category-node",
                                                                    title: "{category.name}",
                                                                    onclick: move |_| select_category(kind, Some(category.id), category_filters, on_navigate),
                                                                    if !category.active { span { class: "inactive-dot", "●" } }
                                                                    span { class: "nav-label", "{category.name}" }
                                                                }
                                                            }
                                                        }
                                                        if catalogs().for_kind(kind).is_empty() && catalog_error().is_none() {
                                                            p { class: "tree-empty", "暂无分类" }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        for item in group.items.iter().filter(|item| master_kind(item.page).is_none()).copied() {
                                            button {
                                                key: "{item.page:?}",
                                                class: if page == item.page { "nav-item nav-child active" } else { "nav-item nav-child" },
                                                title: "{item.label}",
                                                onclick: move |_| {
                                                    set_group_expanded(item.group_id, true, expanded_groups);
                                                    on_navigate.call(item.page);
                                                    context_menu.set(None);
                                                },
                                                oncontextmenu: move |event| {
                                                    open_context_menu(event, ContextTarget::Leaf(item), context_menu)
                                                },
                                                span { class: "nav-child-dot" }
                                                span { class: "nav-label", "{item.label}" }
                                            }
                                        }
                                    } else {
                                        for item in group.items.clone() {
                                            button {
                                                key: "{item.page:?}",
                                                class: if page == item.page { "nav-item nav-child active" } else { "nav-item nav-child" },
                                                title: "{item.label}",
                                                onclick: move |_| {
                                                    set_group_expanded(item.group_id, true, expanded_groups);
                                                    on_navigate.call(item.page);
                                                    context_menu.set(None);
                                                },
                                                oncontextmenu: move |event| {
                                                    open_context_menu(event, ContextTarget::Leaf(item), context_menu)
                                                },
                                                span { class: "nav-child-dot" }
                                                span { class: "nav-label", "{item.label}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(message) = catalog_error() {
                    div { class: "sidebar-error", "{message}" }
                }
                div { class: "sidebar-footer", "右键管理分类 · 点击箭头展开树" }
            }
            main { class: "main",
                div { class: "main-utility-bar",
                    button {
                        class: if page == Page::Notifications { "notification-bell active" } else { "notification-bell" },
                        title: "效期通知中心",
                        onclick: move |_| on_navigate.call(Page::Notifications),
                        span { "◔" }
                        span { "效期通知" }
                        if unread_alerts() > 0 {
                            span { class: "notification-badge", "{unread_alerts()}" }
                        }
                    }
                }
                if let Some(message) = notice {
                    div { class: "alert success notice",
                        "{message}"
                        button { class: "icon-button", onclick: move |_| on_dismiss_notice.call(()), "×" }
                    }
                }
                section { class: "content", key: "content-{refresh_token}",
                    match page {
                        Page::Dashboard => rsx! { Dashboard { user: user.clone() } },
                        Page::Products => rsx! {
                            MasterDataPage {
                                key: "{page:?}",
                                kind: MasterKind::Products, user: user.clone(),
                                selected_category: category_filters().get(MasterKind::Products).0,
                                include_descendants: category_filters().products.1,
                                catalog_revision, on_filter_change: move |value| update_category_filter(category_filters, value),
                                on_catalog_saved: move |_| bump_revision(catalog_revision), on_notice,
                            }
                        },
                        Page::GoodsSkus => rsx! {
                            GoodsPage { key: "{page:?}", user: user.clone(), on_notice }
                        },
                        Page::Warehouses => rsx! {
                            MasterDataPage {
                                key: "{page:?}",
                                kind: MasterKind::Warehouses, user: user.clone(),
                                selected_category: category_filters().get(MasterKind::Warehouses).0,
                                include_descendants: category_filters().warehouses.1,
                                catalog_revision, on_filter_change: move |value| update_category_filter(category_filters, value),
                                on_catalog_saved: move |_| bump_revision(catalog_revision), on_notice,
                            }
                        },
                        Page::Partners => rsx! {
                            MasterDataPage {
                                key: "{page:?}",
                                kind: MasterKind::Partners, user: user.clone(),
                                selected_category: category_filters().get(MasterKind::Partners).0,
                                include_descendants: category_filters().partners.1,
                                catalog_revision, on_filter_change: move |value| update_category_filter(category_filters, value),
                                on_catalog_saved: move |_| bump_revision(catalog_revision), on_notice,
                            }
                        },
                        Page::ProductLinks => rsx! {
                            ProductLinksPage { key: "{page:?}", user: user.clone(), on_notice }
                        },
                        Page::ScalePlu => rsx! {
                            ScalePluPage { key: "{page:?}", user: user.clone(), on_notice }
                        },
                        Page::PriceStrategies => rsx! {
                            PriceStrategyPage { key: "{page:?}", user: user.clone(), on_notice }
                        },
                        Page::PriceLists => rsx! {
                            PriceListsPage { key: "{page:?}", user: user.clone(), on_notice }
                        },
                        Page::AttributeDefinitions => rsx! {
                            AttributeDefinitionsPage { key: "{page:?}", user: user.clone(), on_notice }
                        },
                        Page::Boms => rsx! {
                            BomsPage { key: "{page:?}", user: user.clone(), on_notice }
                        },
                        Page::SerialNumbers => rsx! {
                            SerialNumbersPage { key: "{page:?}", user: user.clone(), on_notice }
                        },
                        Page::MasterDataAudits => rsx! {
                            MasterDataAuditPage { key: "{page:?}", user: user.clone() }
                        },
                        Page::PurchaseOrders => rsx! { OrdersPage { key: "{page:?}", kind: OrderKind::Purchase, user: user.clone(), on_notice } },
                        Page::SalesOrders => rsx! { OrdersPage { key: "{page:?}", kind: OrderKind::Sales, user: user.clone(), on_notice } },
                        Page::Inventory => rsx! { InventoryPage { user: user.clone(), on_notice } },
                        Page::Notifications => rsx! { NotificationsPage {
                            user: user.clone(), on_notice, unread_alerts,
                        } },
                        Page::StockBills => rsx! { StockBillsPage { key: "{page:?}", user: user.clone(), on_notice } },
                        Page::Opening => rsx! { OpeningPage { user: user.clone(), on_notice } },
                        Page::MonthEndClosings => rsx! {
                            MonthEndClosingsPage { user: user.clone(), on_notice }
                        },
                        Page::ImportBatches => rsx! {
                            ImportBatchesPage { user: user.clone(), on_notice }
                        },
                        Page::Foundation => rsx! { FoundationPage {
                            user: user.clone(),
                            on_notice,
                            on_company_saved: move |saved: CompanyDto| {
                                company_title.set(
                                    company_display_name(saved.short_name.as_deref(), &saved.name).to_owned(),
                                );
                            },
                        } },
                        Page::FoodExtension => rsx! { FoodExtensionPage { user: user.clone(), on_notice } },
                        Page::Security => rsx! { SecurityPage { on_password_changed } },
                    }
                }
            }
            if let Some(menu) = context_menu() {
                div {
                    class: "context-menu",
                    role: "menu",
                    style: format!(
                        "left: min({}px, calc(100vw - 230px)); top: min({}px, calc(100vh - 380px));",
                        menu.x, menu.y,
                    ),
                    onclick: move |event| event.stop_propagation(),
                    oncontextmenu: move |event| event.prevent_default(),
                    match menu.target.clone() {
                        ContextTarget::Group(group_id) => {
                            let is_expanded =
                                !sidebar_collapsed() && expanded_groups().contains(&group_id);
                            rsx! {
                                button {
                                    onclick: move |_| {
                                        if !is_expanded {
                                            sidebar_collapsed.set(false);
                                        }
                                        set_group_expanded(
                                            &group_id,
                                            !is_expanded,
                                            expanded_groups,
                                        );
                                        context_menu.set(None);
                                    },
                                    if is_expanded { "折叠" } else { "展开" }
                                }
                                button {
                                    onclick: {
                                        let groups = groups.clone();
                                        move |_| {
                                            sidebar_collapsed.set(false);
                                            expanded_groups.set(
                                                groups
                                                    .iter()
                                                    .map(|group| group.id.to_string())
                                                    .collect(),
                                            );
                                            context_menu.set(None);
                                        }
                                    },
                                    "展开全部"
                                }
                                button {
                                    onclick: move |_| {
                                        expanded_groups.set(HashSet::new());
                                        context_menu.set(None);
                                    },
                                    "折叠全部"
                                }
                            }
                        }
                        ContextTarget::Resource(kind) => rsx! {
                            button {
                                onclick: move |_| {
                                    let mut resources = expanded_resources();
                                    resources.insert(kind);
                                    expanded_resources.set(resources);
                                    sidebar_collapsed.set(false);
                                    context_menu.set(None);
                                },
                                "展开分类"
                            }
                            button {
                                onclick: move |_| {
                                    context_menu.set(None);
                                    bump_revision(catalog_revision)
                                },
                                "刷新分类"
                            }
                            if user.is_admin() {
                                div { class: "context-menu-separator" }
                                button {
                                    onclick: move |_| {
                                        editing_category.set(Some(CategoryEditState {
                                            kind, value: None, parent_id: None,
                                        }));
                                        context_menu.set(None);
                                    },
                                    "新增顶级分类"
                                }
                            }
                        },
                        ContextTarget::Category(kind, category) => {
                            let previous = adjacent_category(catalogs().for_kind(kind), &category, true);
                            let next = adjacent_category(catalogs().for_kind(kind), &category, false);
                            let filter_id = category.id;
                            let parent_id = category.id;
                            let edit_value = category.clone();
                            let up_value = category.clone();
                            let down_value = category.clone();
                            let delete_value = category.clone();
                            rsx! {
                                button {
                                    onclick: move |_| {
                                        select_category(kind, Some(filter_id), category_filters, on_navigate);
                                        context_menu.set(None);
                                    },
                                    "筛选此分类"
                                }
                                if user.is_admin() {
                                    div { class: "context-menu-separator" }
                                    button {
                                        onclick: move |_| {
                                            editing_category.set(Some(CategoryEditState {
                                                kind, value: None, parent_id: Some(parent_id),
                                            }));
                                            context_menu.set(None);
                                        },
                                        "新增子分类"
                                    }
                                    button {
                                        onclick: move |_| {
                                            editing_category.set(Some(CategoryEditState {
                                                kind, value: Some(edit_value.clone()), parent_id: None,
                                            }));
                                            context_menu.set(None);
                                        },
                                        "编辑分类"
                                    }
                                    div { class: "context-menu-separator" }
                                    button {
                                        disabled: previous.is_none(),
                                        onclick: move |_| {
                                            context_menu.set(None);
                                            start_category_move(kind, up_value.clone(), true, catalogs, catalog_revision, catalog_error, on_notice);
                                        },
                                        "上移一级"
                                    }
                                    button {
                                        disabled: next.is_none(),
                                        onclick: move |_| {
                                            context_menu.set(None);
                                            start_category_move(kind, down_value.clone(), false, catalogs, catalog_revision, catalog_error, on_notice);
                                        },
                                        "下移一级"
                                    }
                                    div { class: "context-menu-separator" }
                                    button {
                                        class: "danger",
                                        onclick: move |_| {
                                            catalog_error.set(None);
                                            deleting_category.set(Some((kind, delete_value.clone())));
                                            context_menu.set(None);
                                        },
                                        "删除分类"
                                    }
                                }
                            }
                        }
                        ContextTarget::Leaf(item) => rsx! {
                            button {
                                onclick: move |_| {
                                    set_group_expanded(
                                        item.group_id,
                                        true,
                                        expanded_groups,
                                    );
                                    on_navigate.call(item.page);
                                    context_menu.set(None);
                                },
                                "打开"
                            }
                            button {
                                onclick: move |_| {
                                    context_menu.set(None);
                                    on_refresh.call(());
                                },
                                "刷新当前页"
                            }
                        },
                        ContextTarget::Background => rsx! {
                            button {
                                onclick: {
                                    let groups = groups.clone();
                                    move |_| {
                                        sidebar_collapsed.set(false);
                                        expanded_groups.set(
                                            groups
                                                .iter()
                                                .map(|group| group.id.to_string())
                                                .collect(),
                                        );
                                        context_menu.set(None);
                                    }
                                },
                                "展开全部"
                            }
                            button {
                                onclick: move |_| {
                                    expanded_groups.set(HashSet::new());
                                    context_menu.set(None);
                                },
                                "折叠全部"
                            }
                            button {
                                onclick: move |_| {
                                    context_menu.set(None);
                                    on_refresh.call(());
                                },
                                "刷新当前页"
                            }
                        },
                    }
                    div { class: "context-menu-separator" }
                    button {
                        onclick: move |_| {
                            sidebar_collapsed.set(!sidebar_collapsed());
                            context_menu.set(None);
                        },
                        if sidebar_collapsed() { "展开导航栏" } else { "收起导航栏" }
                    }
                }
            }
            if let Some(edit) = editing_category() {
                div { class: "modal-backdrop", role: "dialog", aria_modal: "true",
                    CategoryEditor {
                        kind: category_kind(edit.kind),
                        categories: catalogs().for_kind(edit.kind).to_vec(),
                        value: edit.value,
                        default_parent: edit.parent_id,
                        on_close: move |_| editing_category.set(None),
                        on_saved: category_saved,
                    }
                }
            }
            if let Some((_kind, category)) = deleting_category() {
                div { class: "modal-backdrop", role: "alertdialog", aria_modal: "true",
                    section { class: "panel confirm-dialog",
                        h3 { "删除分类“{category.name}”？" }
                        p { "仅能删除没有子分类且未被商品、仓库或往来单位引用的空分类。此操作不可撤销。" }
                        if let Some(message) = catalog_error() { div { class: "alert error", "{message}" } }
                        div { class: "form-actions",
                            button { class: "ghost", disabled: delete_busy(), onclick: move |_| deleting_category.set(None), "取消" }
                            button { class: "danger", disabled: delete_busy(), onclick: confirm_delete,
                                if delete_busy() { "删除中…" } else { "确认删除" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MasterKind {
    Products,
    Warehouses,
    Partners,
}

impl MasterKind {
    fn page(self) -> Page {
        match self {
            Self::Products => Page::Products,
            Self::Warehouses => Page::Warehouses,
            Self::Partners => Page::Partners,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderKind {
    Purchase,
    Sales,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NavItem {
    group_id: &'static str,
    page: Page,
    label: &'static str,
    icon: &'static str,
}

#[derive(Clone, Debug)]
struct NavGroup {
    id: &'static str,
    label: &'static str,
    icon: &'static str,
    items: Vec<NavItem>,
}

#[derive(Clone, Debug)]
enum ContextTarget {
    Group(String),
    Resource(MasterKind),
    Category(MasterKind, CategoryDto),
    Leaf(NavItem),
    Background,
}

#[derive(Clone, Debug)]
struct ContextMenuState {
    target: ContextTarget,
    x: f64,
    y: f64,
}

#[derive(Clone)]
struct CategoryFilters {
    products: (Option<Uuid>, bool),
    warehouses: (Option<Uuid>, bool),
    partners: (Option<Uuid>, bool),
}

impl Default for CategoryFilters {
    fn default() -> Self {
        Self {
            products: (None, true),
            warehouses: (None, true),
            partners: (None, true),
        }
    }
}

impl CategoryFilters {
    fn get(&self, kind: MasterKind) -> (Option<Uuid>, bool) {
        match kind {
            MasterKind::Products => self.products,
            MasterKind::Warehouses => self.warehouses,
            MasterKind::Partners => self.partners,
        }
    }

    fn set(&mut self, kind: MasterKind, id: Option<Uuid>, include_descendants: bool) {
        let value = (id, include_descendants);
        match kind {
            MasterKind::Products => self.products = value,
            MasterKind::Warehouses => self.warehouses = value,
            MasterKind::Partners => self.partners = value,
        }
    }
}

#[derive(Clone, Default)]
struct SidebarCatalogs {
    products: Vec<CategoryDto>,
    warehouses: Vec<CategoryDto>,
    partners: Vec<CategoryDto>,
}

impl SidebarCatalogs {
    fn for_kind(&self, kind: MasterKind) -> &[CategoryDto] {
        match kind {
            MasterKind::Products => &self.products,
            MasterKind::Warehouses => &self.warehouses,
            MasterKind::Partners => &self.partners,
        }
    }

    fn set(&mut self, kind: MasterKind, categories: Vec<CategoryDto>) {
        match kind {
            MasterKind::Products => self.products = categories,
            MasterKind::Warehouses => self.warehouses = categories,
            MasterKind::Partners => self.partners = categories,
        }
    }
}

#[derive(Clone)]
struct CategoryEditState {
    kind: MasterKind,
    value: Option<CategoryDto>,
    parent_id: Option<Uuid>,
}

fn master_kind(page: Page) -> Option<MasterKind> {
    match page {
        Page::Products => Some(MasterKind::Products),
        Page::Warehouses => Some(MasterKind::Warehouses),
        Page::Partners => Some(MasterKind::Partners),
        _ => None,
    }
}

fn bump_revision(mut revision: Signal<u64>) {
    revision.set(revision() + 1);
}

fn select_category(
    kind: MasterKind,
    id: Option<Uuid>,
    mut filters: Signal<CategoryFilters>,
    on_navigate: EventHandler<Page>,
) {
    let mut current = filters();
    let include_descendants = current.get(kind).1;
    current.set(kind, id, include_descendants);
    filters.set(current);
    on_navigate.call(kind.page());
}

fn update_category_filter(
    mut filters: Signal<CategoryFilters>,
    (kind, id, include_descendants): (MasterKind, Option<Uuid>, bool),
) {
    let mut current = filters();
    current.set(kind, id, include_descendants);
    filters.set(current);
}

fn start_category_move(
    kind: MasterKind,
    category: CategoryDto,
    move_up: bool,
    catalogs: Signal<SidebarCatalogs>,
    revision: Signal<u64>,
    mut error: Signal<Option<String>>,
    on_notice: EventHandler<String>,
) {
    let Some(sibling) = adjacent_category(catalogs().for_kind(kind), &category, move_up) else {
        return;
    };
    spawn(async move {
        match ApiClient::new()
            .reorder_category(category_kind(kind), category.id, sibling.id)
            .await
        {
            Ok(_) => {
                error.set(None);
                bump_revision(revision);
                on_notice.call("分类顺序已更新".into());
            }
            Err(message) => error.set(Some(message)),
        }
    });
}

fn navigation_groups(user: &CurrentUser) -> Vec<NavGroup> {
    let mut groups = Vec::new();
    if user.is_admin()
        || user.can_manage_purchase()
        || user.can_manage_sales()
        || user.can_manage_inventory()
    {
        let mut items = vec![
            NavItem {
                group_id: "master-data",
                page: Page::Products,
                label: "商品资料",
                icon: "▦",
            },
            NavItem {
                group_id: "master-data",
                page: Page::GoodsSkus,
                label: "物料与 SKU",
                icon: "◇",
            },
            NavItem {
                group_id: "master-data",
                page: Page::Warehouses,
                label: "仓库资料",
                icon: "▣",
            },
            NavItem {
                group_id: "master-data",
                page: Page::Partners,
                label: "往来单位",
                icon: "◎",
            },
            NavItem {
                group_id: "master-data",
                page: Page::ProductLinks,
                label: "商品关联",
                icon: "⇄",
            },
        ];
        if user.is_admin() {
            items.push(NavItem {
                group_id: "master-data",
                page: Page::ScalePlu,
                label: "电子秤与 PLU",
                icon: "⚖",
            });
        }
        items.push(NavItem {
            group_id: "master-data",
            page: Page::PriceStrategies,
            label: "价格策略",
            icon: "¥",
        });
        if user.is_admin() {
            items.push(NavItem {
                group_id: "master-data",
                page: Page::PriceLists,
                label: "价格表",
                icon: "¥",
            });
            items.push(NavItem {
                group_id: "master-data",
                page: Page::Boms,
                label: "BOM / 配方",
                icon: "⌘",
            });
            items.push(NavItem {
                group_id: "master-data",
                page: Page::SerialNumbers,
                label: "序列号",
                icon: "#",
            });
            items.push(NavItem {
                group_id: "master-data",
                page: Page::AttributeDefinitions,
                label: "扩展属性",
                icon: "◈",
            });
            items.push(NavItem {
                group_id: "master-data",
                page: Page::MasterDataAudits,
                label: "主数据审计",
                icon: "◷",
            });
        }
        items.push(NavItem {
            group_id: "master-data",
            page: Page::Opening,
            label: "期初初始化",
            icon: "◧",
        });
        groups.push(NavGroup {
            id: "master-data",
            label: "基础资料",
            icon: "▤",
            items,
        });
    }
    if user.can_manage_purchase() {
        groups.push(NavGroup {
            id: "purchase",
            label: "采购管理",
            icon: "↘",
            items: vec![NavItem {
                group_id: "purchase",
                page: Page::PurchaseOrders,
                label: "采购订单",
                icon: "▤",
            }],
        });
    }
    if user.can_manage_sales() {
        groups.push(NavGroup {
            id: "sales",
            label: "销售管理",
            icon: "↗",
            items: vec![NavItem {
                group_id: "sales",
                page: Page::SalesOrders,
                label: "销售订单",
                icon: "▤",
            }],
        });
    }
    if user.can_manage_inventory() || user.can_manage_purchase() || user.can_manage_sales() {
        let mut items = Vec::new();
        if user.can_manage_inventory() {
            items.push(NavItem {
                group_id: "inventory",
                page: Page::Inventory,
                label: "库存查询",
                icon: "▦",
            });
        }
        items.push(NavItem {
            group_id: "inventory",
            page: Page::StockBills,
            label: "库存单据",
            icon: "▧",
        });
        items.push(NavItem {
            group_id: "inventory",
            page: Page::MonthEndClosings,
            label: "月结管理",
            icon: "∑",
        });
        groups.push(NavGroup {
            id: "inventory",
            label: "库存管理",
            icon: "≋",
            items,
        });
    }
    let mut system_items = vec![
        NavItem {
            group_id: "system",
            page: Page::Foundation,
            label: "基础配置",
            icon: "▥",
        },
        NavItem {
            group_id: "system",
            page: Page::FoodExtension,
            label: "食品扩展",
            icon: "❧",
        },
    ];
    if user.is_admin() {
        system_items.push(NavItem {
            group_id: "system",
            page: Page::ImportBatches,
            label: "数据导入",
            icon: "⇪",
        });
    }
    system_items.push(NavItem {
        group_id: "system",
        page: Page::Security,
        label: "安全设置",
        icon: "⚙",
    });
    groups.push(NavGroup {
        id: "system",
        label: "系统设置",
        icon: "⚙",
        items: system_items,
    });
    groups
}

fn toggle_group(id: &str, expanded_groups: Signal<HashSet<String>>) {
    let expand = !expanded_groups().contains(id);
    set_group_expanded(id, expand, expanded_groups);
}

fn set_group_expanded(id: &str, expanded: bool, mut expanded_groups: Signal<HashSet<String>>) {
    let mut next = expanded_groups();
    if expanded {
        next.insert(id.to_string());
    } else {
        next.remove(id);
    }
    expanded_groups.set(next);
}

fn open_context_menu(
    event: MouseEvent,
    target: ContextTarget,
    mut context_menu: Signal<Option<ContextMenuState>>,
) {
    event.prevent_default();
    event.stop_propagation();
    let point = event.data().coordinates().client();
    context_menu.set(Some(ContextMenuState {
        target,
        x: point.x,
        y: point.y,
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn user(role: &str) -> CurrentUser {
        CurrentUser {
            id: Uuid::new_v4(),
            tenant_id: Uuid::new_v4(),
            username: role.into(),
            display_name: role.into(),
            role: role.into(),
        }
    }

    #[test]
    fn company_title_prefers_short_name_and_falls_back_to_name() {
        assert_eq!(
            company_display_name(Some(" 示例商贸 "), "示例商贸有限公司"),
            "示例商贸"
        );
        assert_eq!(
            company_display_name(Some("  "), "示例商贸有限公司"),
            "示例商贸有限公司"
        );
        assert_eq!(
            company_display_name(None, "示例商贸有限公司"),
            "示例商贸有限公司"
        );
    }

    #[test]
    fn navigation_groups_follow_role_permissions() {
        let admin: Vec<_> = navigation_groups(&user("admin"))
            .into_iter()
            .map(|group| group.id)
            .collect();
        assert_eq!(
            admin,
            vec!["master-data", "purchase", "sales", "inventory", "system"]
        );

        let sales: Vec<_> = navigation_groups(&user("sales"))
            .into_iter()
            .map(|group| group.id)
            .collect();
        assert_eq!(sales, vec!["master-data", "sales", "inventory", "system"]);

        let warehouse: Vec<_> = navigation_groups(&user("warehouse"))
            .into_iter()
            .map(|group| group.id)
            .collect();
        assert_eq!(warehouse, vec!["master-data", "inventory", "system"]);
    }

    #[test]
    fn category_filters_default_to_descendants_and_remain_independent() {
        let mut filters = CategoryFilters::default();
        for kind in [
            MasterKind::Products,
            MasterKind::Warehouses,
            MasterKind::Partners,
        ] {
            assert_eq!(filters.get(kind), (None, true));
        }

        let product_id = Uuid::new_v4();
        filters.set(MasterKind::Products, Some(product_id), false);
        assert_eq!(filters.get(MasterKind::Products), (Some(product_id), false));
        assert_eq!(filters.get(MasterKind::Warehouses), (None, true));
        assert_eq!(filters.get(MasterKind::Partners), (None, true));

        let warehouse_id = Uuid::new_v4();
        filters.set(MasterKind::Warehouses, Some(warehouse_id), true);
        assert_eq!(filters.get(MasterKind::Products), (Some(product_id), false));
        assert_eq!(
            filters.get(MasterKind::Warehouses),
            (Some(warehouse_id), true)
        );
        assert_eq!(filters.get(MasterKind::Partners), (None, true));
    }

    #[test]
    fn master_data_group_contains_resources_and_opening_page() {
        let groups = navigation_groups(&user("admin"));
        let master_data = groups
            .iter()
            .find(|group| group.id == "master-data")
            .unwrap();
        let pages: Vec<_> = master_data.items.iter().map(|item| item.page).collect();
        assert_eq!(
            pages,
            vec![
                Page::Products,
                Page::GoodsSkus,
                Page::Warehouses,
                Page::Partners,
                Page::ProductLinks,
                Page::ScalePlu,
                Page::PriceStrategies,
                Page::PriceLists,
                Page::Boms,
                Page::SerialNumbers,
                Page::AttributeDefinitions,
                Page::MasterDataAudits,
                Page::Opening,
            ]
        );

        let sales_pages: Vec<_> = navigation_groups(&user("sales"))
            .into_iter()
            .find(|group| group.id == "master-data")
            .unwrap()
            .items
            .into_iter()
            .map(|item| item.page)
            .collect();
        assert!(!sales_pages.contains(&Page::MasterDataAudits));
        assert!(
            !sales_pages.contains(&Page::ScalePlu),
            "电子秤设备和 PLU 入口仅管理员可见，与后端 403 保持一致"
        );
    }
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

fn company_display_name<'a>(short_name: Option<&'a str>, name: &'a str) -> &'a str {
    short_name
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| name.trim())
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
fn SecurityPage(on_password_changed: EventHandler<()>) -> Element {
    let mut current_password = use_signal(String::new);
    let mut new_password = use_signal(String::new);
    let mut confirmation = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);

    let submit = move |event: dioxus::prelude::Event<dioxus::prelude::FormData>| {
        event.prevent_default();
        if busy() {
            return;
        }
        if new_password() != confirmation() {
            error.set(Some("两次输入的新密码不一致".into()));
            return;
        }
        let current = current_password();
        let new = new_password();
        busy.set(true);
        error.set(None);
        spawn(async move {
            match ApiClient::new().change_password(current, new).await {
                Ok(()) => {
                    current_password.set(String::new());
                    new_password.set(String::new());
                    confirmation.set(String::new());
                    busy.set(false);
                    on_password_changed.call(());
                }
                Err(message) => {
                    error.set(Some(message));
                    busy.set(false);
                }
            }
        });
    };

    rsx! {
        article { class: "panel security-panel",
            h3 { "修改密码" }
            p { class: "muted", "新密码需为 12–128 个字符。修改成功后，当前用户的所有登录会话将立即失效。" }
            form { class: "form-grid", onsubmit: submit,
                label { "当前密码"
                    input {
                        r#type: "password",
                        autocomplete: "current-password",
                        value: "{current_password}",
                        oninput: move |event| current_password.set(event.value()),
                    }
                }
                label { "新密码"
                    input {
                        r#type: "password",
                        autocomplete: "new-password",
                        minlength: "12",
                        maxlength: "128",
                        value: "{new_password}",
                        oninput: move |event| new_password.set(event.value()),
                    }
                }
                label { "确认新密码"
                    input {
                        r#type: "password",
                        autocomplete: "new-password",
                        minlength: "12",
                        maxlength: "128",
                        value: "{confirmation}",
                        oninput: move |event| confirmation.set(event.value()),
                    }
                }
                if let Some(message) = error() {
                    div { class: "alert error", "{message}" }
                }
                button { class: "primary", disabled: busy(), if busy() { "正在修改…" } else { "修改密码" } }
            }
        }
    }
}

#[component]
fn Dashboard(user: CurrentUser) -> Element {
    rsx! {
        div { class: "hero",
            div {
                span { class: "eyebrow", "账房总览 · LEDGER" }
                h1 { "你好，" em { "{user.display_name}" } }
                p { "从基础资料建账，到采购入库、销售出库与库存盘点，每一笔业务都在统一的事务边界内流转，台账与余额始终对齐。" }
            }
            div { class: "hero-badge", "领域驱动 · 账实相符" }
        }
        div { class: "stat-grid",
            article { class: "stat-card", span { "01" }, h3 { "领域驱动" }, p { "聚合状态机与业务规则集中管理。" } }
            article { class: "stat-card", span { "02" }, h3 { "库存可信" }, p { "行锁、幂等、不可变台账与 Outbox。" } }
            article { class: "stat-card", span { "03" }, h3 { "租户隔离" }, p { "所有业务查询强制携带租户上下文。" } }
            article { class: "stat-card", span { "04" }, h3 { "易于扩展" }, p { "通过事件、策略端口与元数据扩展行业能力。" } }
        }
        article { class: "panel",
            div { class: "panel-header",
                h3 { "账房指引" }
                span { class: "muted", "按流程逐步建账与日常作业" }
            }
            div { class: "capability-grid",
                div { class: "capability-card",
                    strong { "① 建基础资料" }
                    p { "先维护商品、仓库、往来单位与分类，再做期初初始化，确立账面起点。" }
                }
                div { class: "capability-card",
                    strong { "② 采购入库" }
                    p { "创建采购单并提交，按明细入库；系统锁定余额并写入台账。" }
                }
                div { class: "capability-card",
                    strong { "③ 销售出库" }
                    p { "创建销售单并提交，校验可用库存后出库，库存不足则整单回滚。" }
                }
                div { class: "capability-card",
                    strong { "④ 盘点与调整" }
                    p { "通过库存调整修正实盘差异，保留完整审计轨迹，不直接改余额。" }
                }
            }
        }
        if user.can_manage_inventory() {
            article { class: "panel",
                h3 { "库存操作规范" }
                p { class: "muted", "采购入库和销售出库会锁定库存余额并写入台账；盘点和纠错请使用库存调整，不要直接修改余额。" }
            }
        }
    }
}
