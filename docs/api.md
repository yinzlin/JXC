# API 约定

## 1. 基本协议

- Base path：`/api`。
- 数据格式：JSON；数量与金额推荐使用字符串形式的定点数。
- 认证：登录后由浏览器保存 `jxc_session` HttpOnly Cookie。
- 写请求：除登录/退出外必须提供 `Idempotency-Key`，建议使用 UUID。
- 追踪：可传 `X-Request-ID`（1–128 字符且不含控制字符），响应总是返回该头。

成功响应：

```json
{ "data": { "id": "..." } }
```

分页响应：

```json
{
  "data": {
    "items": [],
    "total": 0,
    "limit": 50,
    "offset": 0
  }
}
```

`limit` 范围 1–200，默认 50；`offset >= 0`。列表使用稳定排序键，禁止无界查询。

错误响应：

```json
{ "code": "VALIDATION_ERROR", "message": "参数不合法" }
```

| HTTP | code | 含义 |
| --- | --- | --- |
| 400 | `VALIDATION_ERROR` | 请求或领域校验失败 |
| 400 | — | 缺少幂等键或 JSON 解析失败 |
| 401 | `UNAUTHORIZED` | 未登录或会话失效 |
| 403 | `FORBIDDEN` | 角色无权 |
| 404 | `NOT_FOUND` | 资源不存在或不属于当前租户 |
| 409 | `CONFLICT` / `INVALID_STATE` / `INSUFFICIENT_STOCK` | 幂等键冲突、状态冲突或库存不足 |
| 429 | `RATE_LIMITED` | 分类限流或并发上限 |
| 504 | `REQUEST_TIMEOUT` | 超过分类处理时间 |
| 500 | `INTERNAL_ERROR` | 不向客户端暴露内部错误详情 |
| 503 | `NOT_READY` | 就绪检查失败 |

## 2. 路由

| 方法 | 路径 | 说明 | 权限 |
| --- | --- | --- | --- |
| POST | `/api/auth/login` | 登录 | 匿名 |
| POST | `/api/auth/logout` | 退出 | 已登录 |
| GET | `/api/auth/me` | 当前用户 | 已登录 |
| GET | `/api/auth/permissions` | 当前角色权限 | 已登录 |
| GET/POST | `/api/products` | 商品分页/创建 | 查询已登录；创建管理员 |
| GET/PUT/DELETE | `/api/products/{id}` | 商品详情/更新/软删除 | 查询已登录；写管理员 |
| GET/POST | `/api/warehouses` | 仓库分页/创建 | 查询已登录；创建管理员 |
| GET/PUT/DELETE | `/api/warehouses/{id}` | 仓库详情/更新/软删除 | 查询已登录；写管理员 |
| GET/POST | `/api/partners` | 往来单位分页/创建 | 查询已登录；创建管理员 |
| GET/PUT/DELETE | `/api/partners/{id}` | 往来单位详情/更新/软删除 | 查询已登录；写管理员 |
| GET/POST | `/api/products/{id}/units` | 商品多单位列表/新增 | 查询已登录；写管理员 |
| PUT | `/api/products/{id}/units/{unit_id}` | 修改商品多单位 | 管理员 |
| PUT | `/api/{products｜warehouses｜partners}/{id}/display-alias` | 选择对外展示 / 打印别名，传 `null` 恢复主名称 | 管理员 |
| GET/POST | `/api/{products｜warehouses｜partners}/{id}/aliases` | 有序别名列表/新增 | 查询已登录；写管理员 |
| PUT/DELETE | `/api/{products｜warehouses｜partners}/{id}/aliases/{alias_id}` | 修改/删除别名 | 管理员 |
| GET/POST | `/api/product-partner-links` | 商品往来单位报价/供货关系 | 查询已登录；写管理员 |
| PUT | `/api/product-partner-links/{id}` | 修改商品往来单位关系 | 管理员 |
| GET/POST | `/api/opening-initialization` | 查询期初/执行一次性初始化 | 查询已登录；初始化管理员 |
| GET/PUT | `/api/company` | 当前租户公司信息查询/更新 | 查询已登录；更新管理员 |
| GET/POST | `/api/departments` | 部门列表/创建 | 查询已登录；写管理员 |
| PUT | `/api/departments/{id}` | 修改部门 | 管理员 |
| GET/POST | `/api/employees` | 人员列表/创建 | 查询已登录；写管理员 |
| PUT | `/api/employees/{id}` | 修改人员 | 管理员 |
| GET/POST | `/api/unit-groups` | 单位组列表/创建 | 查询已登录；写管理员 |
| PUT | `/api/unit-groups/{id}` | 修改单位组及单位 | 管理员 |
| GET/POST | `/api/dictionaries` | 基础字典列表/创建 | 查询已登录；写管理员 |
| PUT | `/api/dictionaries/{id}` | 修改字典项 | 管理员 |
| GET | `/api/settings` | 系统参数列表 | 已登录 |
| PUT | `/api/settings/{key}` | 新增或覆盖系统参数 | 管理员 |
| GET | `/api/foundation/options` | 成本方式、字典、角色和扩展目录 | 已登录 |
| GET | `/api/foundation/food-extension` | 食品扩展状态与能力目录 | 已登录 |
| PUT | `/api/foundation/food-extension/products/{product_id}` | 保存食品商品扩展档案 | 管理员 |
| GET/POST | `/api/purchase-orders` | 采购单分页/创建 | 采购/管理员 |
| GET | `/api/purchase-orders/{id}` | 采购单详情 | 已登录 |
| POST | `/api/purchase-orders/{id}/submit` | 提交采购单 | 采购/管理员 |
| POST | `/api/purchase-orders/{id}/cancel` | 取消采购单 | 采购/管理员 |
| POST | `/api/purchase-orders/{id}/receive` | 采购入库 | 仓库/采购/管理员 |
| GET/POST | `/api/sales-orders` | 销售单分页/创建 | 销售/管理员 |
| GET | `/api/sales-orders/{id}` | 销售单详情 | 已登录 |
| POST | `/api/sales-orders/{id}/submit` | 提交销售单 | 销售/管理员 |
| POST | `/api/sales-orders/{id}/cancel` | 取消销售单 | 销售/管理员 |
| POST | `/api/sales-orders/{id}/ship` | 销售出库 | 仓库/销售/管理员 |
| GET/POST | `/api/product-categories` | 商品分类树/创建 | 查询已登录；创建管理员 |
| POST | `/api/product-categories/reorder` | 同层相邻分类交换排序 | 管理员 |
| PUT/DELETE | `/api/product-categories/{id}` | 修改/物理删除空分类 | 管理员 |
| GET/POST | `/api/warehouse-categories` | 仓库分类树/创建 | 查询已登录；创建管理员 |
| POST | `/api/warehouse-categories/reorder` | 同层相邻分类交换排序 | 管理员 |
| PUT/DELETE | `/api/warehouse-categories/{id}` | 修改/物理删除空分类 | 管理员 |
| GET/POST | `/api/partner-categories` | 往来单位分类树/创建 | 查询已登录；创建管理员 |
| POST | `/api/partner-categories/reorder` | 同层相邻分类交换排序 | 管理员 |
| PUT/DELETE | `/api/partner-categories/{id}` | 修改/物理删除空分类 | 管理员 |
| GET | `/api/inventory/balances` | 库存余额分页 | 已登录 |
| GET | `/api/inventory/movements` | 库存台账分页 | 已登录 |
| POST | `/api/inventory/adjustments` | 正/负向库存调整 | 仓库/管理员 |
| GET | `/health/live` | 存活检查 | 匿名 |
| GET | `/health/ready` | 数据库就绪检查 | 匿名 |

## 3. 通用基础资料与行业扩展

### 通用主数据

- 商品、仓库、往来单位的编码在租户内唯一；删除采用软删除，历史单据仍可引用。
- 商品 `keyword` 搜索匹配商品 SKU、名称、商品别名，以及已启用商品往来单位关系中的往来单位主编码、名称、名称/编码别名和该关系维护的专属商品名称、专属商品编码。命中后返回对应的本系统商品。
- 商品多单位保存 `factor_to_base`，表示一个该单位等于多少个基准单位；基准单位换算率必须为 1。
- 单位组是单位定义模板，不会自动复制到商品；商品实际换算仍由商品单位接口维护。
- 部门树禁止环，人员必须引用当前租户的有效部门；仓库负责人必须引用当前租户的有效人员。
- 字典类型为 `region`、`settlement_method`、`movement_type`、`currency`、`price_level`；字典项创建后不能修改类型。
- 系统参数值为任意 JSON，序列化后不超过 16 KiB。`inventory.costing_method` 仅接受 `moving_average`、`monthly_average`、`fifo`；当前版本仅提供参数脚手架，不表示已实现对应成本核算算法。
- 所有引用在应用层或写事务内按 `tenant_id` 复查；跨租户 ID 视为不存在或校验失败。

### 公司（租户）档案

`GET /api/company` 返回当前登录租户的公司信息，`PUT /api/company` 使用 `Idempotency-Key` 更新。请求和响应字段包括 `name`、`short_name`、`unified_social_credit_code`、`contact_name`、`phone`、`email`、`address`、`invoice_title`、`tax_number`、`invoice_address`、`invoice_phone`、`invoice_email`、`bank_name`、`bank_account_name`、`bank_account_no`、`remark`；响应另含 `tenant_id`、`created_at` 和 `updated_at`。其中 `short_name` 为公司简称，`invoice_*` 与 `tax_number` 为开票信息，`bank_*` 为银行账户信息。

租户 ID 只来自登录会话，请求体不能指定或切换租户；仓储查询和写入均按当前 `tenant_id` 隔离，因此每个公司只能查看和修改自己的档案。公司名称更新会同步 `tenants.name`。已有租户在迁移时自动建立公司档案，新租户初始化时自动建立。

### 有序别名与对外名称

商品、仓库、往来单位的原名称变更历史已并入别名表，旧 `name-history` 接口和三张历史名称表不再提供。历史别名 `source="rename"`，只读且保留原历史 ID、变更时间、操作人和原因；手工别名 `source="manual"`。

- `sort_order` 从 1 开始，在租户内同一资料、同一别名类型下唯一；新增别名取当前类型最大顺序号加 1，删除不重排其他别名。
- 新增别名请求支持 `alias_type`：`name` 为名称别名（默认），`code` 为编码别名；编码别名仅往来单位支持，长度不超过 64，且拥有独立顺序号。名称别名与编码别名允许同名。
- 手工别名可以修改名称、启停和顺序号；与手工别名交换顺序，目标顺序被历史别名占用时返回冲突。历史别名不能修改、停用或删除。
- 重复历史名称允许保留；仅手工别名在同一资料、同一别名类型内保持名称唯一。
- `PUT .../display-alias` 请求体为 `{ "sort_order": 1 }`；`sort_order=null` 清除选择。只能选择当前资料已启用的名称别名，编码别名不能作为对外展示名称；展示偏好保存 `alias_id`，调整顺序不会改变所选别名。
- 商品、仓库、往来单位响应提供 `display_name`、`display_alias_id`、`display_alias_sort_order`。别名不存在、停用或偏好失效时回退主名称。
- 采购单响应提供 `supplier_display_name`、`warehouse_display_name`，销售单响应提供 `customer_display_name`、`warehouse_display_name`，订单明细提供 `product_display_name`，供页面和打印统一取用。

### 期初初始化

`POST /api/opening-initialization` 的库存行使用商品基准单位数量和基准单位成本单价；应收、应付、预收、预付金额均填写正数，方向由 `kind` 表达。每个租户只允许一次上线期初初始化：已有期初记录、库存流水、库存余额、采购单或销售单时拒绝执行。成功后在同一个事务内写期初档案、库存余额、库存流水和财务期初余额行；财务期初行不等同于完整总账。

### 食品行业可选扩展

食品扩展默认关闭，通过系统参数 `industry.food.enabled` 显式启用。食品档案使用独立表，不向通用商品主表增加批次、效期、产地或检疫字段。停用扩展后档案数据保留，重新启用后可继续维护。`track_batch`、`track_expiry`、`require_origin`、`require_quarantine` 当前仅是能力边界配置；完整批次库存、效期预警和检疫流程尚未实现，也不会改变通用库存流水结构。

## 4. 幂等语义

幂等唯一键是 `(tenant_id, idempotency_key)`。同一租户内把键复用于不同对象或不同操作会返回冲突。创建、提交、取消、入库、出库和调整重复提交不会产生重复业务记录或库存流水；创建重放返回首次持久化实体，提交/取消重放在数据库状态校验前识别并返回当前实体。PostgreSQL 按租户和幂等键使用事务咨询锁串行化同键写入，SQLite 通过 `BEGIN IMMEDIATE` 达到同样效果。

分类排序请求使用 `category_id` 与 `sibling_id`，只允许交换相同父分类下相邻的节点，成功后同层按稳定顺序重新编号为 `0, 10, 20...`。同一幂等键重放只返回当前分类树，不再次移动。分类最多 16 层，禁止环；删除仅允许无子分类且未被商品、仓库或往来单位引用的空分类。

## 5. 限流与超时

| 分类 | 每分钟每 IP | 并发 | 超时 |
| --- | ---: | ---: | ---: |
| 登录 | 10 | 16 | 5s |
| 查询 | 600 | 128 | 10s |
| 写入 | 300 | 64 | 15s |

配置 Redis 时跨实例计数；Redis 建连、获取 permit 或 Lua 命令失败/超时时回退进程内限流。健康检查不受分类限流影响。
