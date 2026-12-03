# 09 前端 Web 层（jxc-web）

前端统一采用 **Dioxus 0.7（Web / WASM）**，不使用其他框架混编。目标同时兼容桌面浏览器与移动 Web。

## 1. 应用入口与结构

| 文件 | 作用 |
| --- | --- |
| [main.rs](../../crates/web/src/main.rs) | `dioxus::launch(jxc_web::App)` |
| [lib.rs](../../crates/web/src/lib.rs) | 模块声明，导出 `App` |
| [app.rs](../../crates/web/src/app.rs) | 根组件、登录态检查、登录页、`Page` 枚举 |
| [layout.rs](../../crates/web/src/layout.rs) | `AppShell`：侧边栏、导航、分类筛选、上下文菜单、安全设置、仪表盘、分页 |
| [styles.css](../../crates/web/src/styles.css) | 全站样式，`app.rs` 中 `include_str!` 内嵌 |

### Page 枚举

```rust
pub enum Page {
    Dashboard, Products, Warehouses, Partners,
    PurchaseOrders, SalesOrders, Inventory, Opening,
    Foundation, FoodExtension, Security,
}
```

`App` 组件状态：

- `user: Option<CurrentUser>`：启动时调用 `ApiClient::me()` 恢复登录态。
- `checking`：加载中占位。
- `page`：当前页面。
- `refresh_token: u64`：递增以触发页面刷新。
- `notice`：全局提示。

未登录显示 `LoginPage`，登录成功进入 `AppShell`。

## 2. AppShell 布局与交互

[layout.rs](../../crates/web/src/layout.rs)

`AppShell` 负责：

- 左侧导航分组（按角色过滤）。
- 商品/仓库/往来单位分类树：展开状态、分类筛选、右键上下文菜单。
- 分类新增/编辑/删除/排序弹窗。
- 顶栏公司名称（来自 `GET /api/company` 的 `short_name` 或 `name`）。
- 全局提示与刷新信号。
- 页面内容分发。

### 导航分组（按 RBAC 过滤）

| 分组 | 菜单 | 可见条件 |
| --- | --- | --- |
| 基础资料 | 商品资料、仓库资料、往来单位、期初初始化 | 管理员/采购/销售/仓库任一 |
| 采购管理 | 采购订单 | `can_manage_purchase` |
| 销售管理 | 销售订单 | `can_manage_sales` |
| 库存管理 | 库存查询 | `can_manage_inventory` |
| 系统设置 | 基础配置、食品扩展、安全设置 | 所有登录用户（写操作仍需管理员） |

菜单隐藏只是体验优化，最终权限由后端接口判定。

### 通用组件

- `Pagination(total, offset, limit, on_change)`
- `ConfirmDialog`
- `CategorySelect`
- `ImageLightbox`、`ImageUrlField`
- `StatusTag`

## 3. 页面模块

| 文件 | 页面/组件 | 职责 |
| --- | --- | --- |
| `master_data.rs` | `MasterDataPage`、`ProductForm`、`WarehouseForm`、`PartnerForm` | 三主数据列表、搜索、分类过滤、分页、新建/编辑 |
| `catalog_ui.rs` | `CategoryEditor`、`NamingPanel`、`ProductDetail`、`ProductEditor`、`UnitEditor`、`LinkEditor`、`PartnerDetail`、`PartnerEditor`、`WarehouseDetail`、`WarehouseEditor` | 分类树、别名/展示别名、商品多单位、商品往来单位报价关系、图片上传 |
| `orders.rs` | `OrdersPage`、`OrderForm`、`PurchaseDetail`、`SalesDetail`、`status_label/status_class` | 采购/销售单列表、创建、提交、取消、入库/出库 |
| `inventory.rs` | `InventoryPage`、`AdjustForm` | 库存余额、流水、正负调整 |
| `opening_ui.rs` | `OpeningPage`、`OpeningSummary` | 期初查询与一次性初始化 |
| `foundation_ui.rs` | `FoundationPage`、`CompanyPanel/Editor`、`DepartmentsPanel/Editor`、`EmployeesPanel/Editor`、`UnitGroupsPanel/Editor`、`DictionariesPanel/Editor` | 公司、部门、人员、单位组、字典 |
| `settings_ui.rs` | `SettingsPanel`、`SettingEditor` | 系统参数（JSON 值） |
| `food_ui.rs` | `FoodExtensionPage`、`FoodProfileEditor` | 食品扩展开关与商品档案 |

## 4. API 客户端

[api.rs](../../crates/web/src/api.rs)

```rust
const API_BASE: &str = match option_env!("JXC_API_BASE_URL") {
    Some(value) => value,
    None => "",
};
const API_TIMEOUT: Duration = Duration::from_secs(15);
```

- 默认同源（空 base），前端由后端内嵌或反向代理时无需配置。
- 编译期可通过 `JXC_API_BASE_URL` 指定独立 API 地址。
- 浏览器自动携带 `jxc_session` Cookie。
- 所有写方法自动生成 `Idempotency-Key: <uuid simple>`（登出除外）。
- 统一解包 `{ "data": ... }`；非 2xx 优先读取 `ApiError.message`，否则按状态码给中文提示。
- WASM 目标使用 `gloo-timers` + `select` 实现超时；非 WASM 使用 reqwest 超时。

方法分组（节选）：

| 分组 | 方法 |
| --- | --- |
| 认证 | `login`、`logout`、`me`、`change_password` |
| 商品 | `products_page`、`products_filtered`、`product`、`create/update/delete_product` |
| 仓库/往来单位 | 对应的 page/filtered/get/create/update/delete |
| 分类 | `categories`、`create/update/delete_category`、`reorder_category` |
| 别名 | `aliases`、`create/update/delete_alias`、`set_display_alias` |
| 多单位 | `product_units`、`create/update_product_unit` |
| 报价关系 | `product_partner_links`、`create/update/delete_product_partner_link` |
| 订单 | `purchase_orders_page`、`purchase_order`、`create_purchase_order`、`purchase_action`；销售对称 |
| 库存 | `balances_page`、`movements_page`、`adjust_stock` |
| 期初 | `opening_initialization`、`initialize_opening` |
| 基础配置 | `company/save_company`、部门、人员、单位组、字典、设置、食品扩展 |

## 5. 状态管理约定

- 使用 Dioxus `use_signal` 保存页面局部状态。
- 使用 `use_effect` 做数据加载副作用。
- 刷新通过递增 `refresh_token` / `catalog_revision` 触发，而不是手工逐项更新。
- 列表名称/别名变更后需要显式刷新列表，避免旧 DTO 残留（项目历史坑：`use_reactive` 对 revision 监听失效，改用普通 `use_effect`）。
- `select` 的选中态通过每个 `option` 的 `selected` 属性绑定，而不是依赖 `select.value`（Dioxus 已知行为）。

## 6. 布局与高度约定

为保证列表在任意浏览器缩放下占满整页：

- `html`、`body`、Dioxus 挂载点、`.app-shell`、`.master-main`、`.master-content` 形成完整高度链。
- 使用 `height: 100vh` + `flex: 1` + `min-height: 0`，不使用硬编码计算高度。
- 表格容器纵向滚动，表头 `position: sticky` 固定。

## 7. 开发与构建

```powershell
# 开发
Set-Location crates/web
dx serve --platform web --package jxc-web

# 发布构建（内嵌 Web 前必须先执行）
Set-Location crates/web
dx build --platform web --release --package jxc-web
Set-Location ..\..
cargo build -p jxc-server --release --no-default-features --features sqlite,embedded-web
```

注意：修改 CSS 或前端代码后，必须**同时**执行 `dx build` 与后端 release 构建，否则二进制内嵌的仍是旧资源。
