# API 约定

## 1. 基本协议

- Base path：`/api`。
- 数据格式：JSON；数量与金额推荐使用字符串形式的定点数。
- 认证：登录后由浏览器保存 `jxc_session` HttpOnly Cookie。
- 写请求：除登录/退出外必须提供 `Idempotency-Key`，长度 **8–128 字符**；同一键在同一租户内复用于不同操作/对象会冲突。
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
| GET/POST | `/api/products` | 旧商品分页/创建；显式传 `create_shared_goods=true` 时同时创建 goods/SKU/绑定（省略时为 false，保持旧客户端兼容） | 查询已登录；创建管理员 |
| GET/PUT/DELETE | `/api/products/{id}` | 旧商品详情/更新/删除（绑定 goods 时联动停用或按引用物理删除） | 查询已登录；写管理员 |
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
| GET | `/api/inventory/balances` | 旧库存余额分页（兼容入口） | 已登录 |
| GET | `/api/inventory/movements` | 旧库存台账分页（兼容入口） | 已登录 |
| POST | `/api/inventory/adjustments` | 旧商品正/负向库存调整 | 仓库/管理员 |
| GET/POST | `/api/v2/goods`、`/api/v2/goods/search` | v2 物料列表/服务端搜索；`/search` 分页，普通列表供选择器使用 | 已登录 |
| POST | `/api/v2/goods/with-default-sku` | 简易创建物料 + rate=1 默认 SKU | 主数据写权限 |
| GET/PUT | `/api/v2/goods/{id}` | 物料详情/编辑（含参考价、图片、开关） | 查询已登录；写需主数据权限 |
| GET | `/api/v2/goods/{id}/deactivation-impact` | 物料停用前未审核单据影响 | 已登录 |
| GET/POST | `/api/v2/goods/{id}/merge-impact`、`/api/v2/goods/{id}/merge` | 合并预览/事务化合并 | 管理员/主数据写权限 |
| GET/POST | `/api/v2/skus`、`/api/v2/skus/scan` | SKU 列表/创建、统一扫码解析 | 已登录 / 主数据写权限 |
| GET/PUT | `/api/v2/skus/{id}` | SKU 详情/编辑 | 查询已登录；写需主数据权限 |
| GET | `/api/v2/skus/{id}/deactivation-impact` | SKU 停用影响 | 已登录 |
| GET/POST | `/api/v2/skus/{id}/legacy-product`、`.../ensure` | 查询/显式创建旧商品载体 | 查询已登录 / 主数据写权限 |
| GET/POST | `/api/v2/product-sku-bindings`、`/api/v2/product-sku-bindings/ensure-default` | 旧商品↔SKU 绑定/生成默认物料 | 读已登录；写需主数据权限 |
| GET/POST | `/api/v2/skus/{id}/scale-codes`，PUT/DELETE `.../{code_id}` | 以 SKU 为中心的电子秤 PLU 维护 | 管理员/主数据写权限 |
| GET/POST/DELETE | `/api/v2/external-mappings`、`/source`、`/{id}` | 外部编码映射查询、手工绑定/解绑 | 查询已登录；绑定/解绑管理员 |
| GET | `/api/v2/master-data-audits` | 物料/SKU 及旧主数据字段差异审计 | 管理员 |
| GET/POST | `/api/stock-bills`，GET `/api/stock-bills/export` | 统一库存单据分页/创建、CSV 导出 | 按单据类型与仓库权限 |
| GET | `/api/stock-bills/{id}` | 单据详情与执行记录 | 源/目标/在途仓可读 |
| POST | `/api/stock-bills/{id}/submit`、`/approve`、`/void`、`/execute`、`/recount` | 提交/审核/作废/执行/重算盘点快照 | 按类型、角色与仓库写权限 |
| POST | `/api/stock-bills/{id}/reverse-execute` | 反审核已执行/已关闭单据，生成反向流水并恢复为已审核；无请求体 | 管理员，且具备源/目标/在途仓写权限；同事务审计 |
| POST | `/api/stock-bills/{id}/receive-transit` | 在途调拨分批到货/差额核销 | 仓库/管理员及三仓权限 |
| GET | `/api/stock-bills/count-policy` | 盘点冻结与盘盈成本策略 | 已登录 |
| GET | `/api/v2/accounting-periods`、`/api/v2/accounting-periods/{YYYY-MM}` | 期间列表（可选 from/to）或单月状态；无记录月份为 implicit open | 已登录 |
| POST | `/api/v2/accounting-periods/{YYYY-MM}/close`、`/reopen` | 结账/反结账；幂等，反结账必须在 JSON body 写 `reason` | 管理员；同事务审计 |
| GET/POST | `/api/v2/stocks`、`/api/v2/stock-flows` | v2 批次库存/流水查询 | 可读仓库范围 |
| GET | `/api/v2/stocks/reconciliation` | 数量/金额/逐笔余额只读对账 | 可读仓库范围 |
| GET | `/api/v2/stocks/expiring` | 临期/过期批次 | 可读仓库范围 |
| GET | `/api/v2/stocks/expired-release-audits` | 过期放行审计查询 | 管理员/仓库 |
| GET/POST | `/api/v2/stock-reservations`；POST `.../{id}/release`、`.../{id}/consume` | 预占创建/释放/消耗；GET 详情与事件 | 仓库权限 |
| GET/POST | `/api/v2/expiry-alerts`、`/summary`、`/{id}/read`、`/{id}/handle`、`/read-all` | 效期预警、已读与处理 | 仓库范围；处理管理员/仓库 |
| GET/PUT | `/api/v2/expiry-alerts/webhook-config`，POST `/scan` | Webhook 配置与管理员立即扫描 | 管理员 |
| GET/POST | `/api/price-strategies`，PUT/DELETE `/api/price-strategies/{id}` | 旧商品价格策略 CRUD（可按 `sku_id` 过滤） | 管理员 |
| GET/POST | `/api/products/{id}/barcodes`，PUT/DELETE `.../{barcode_id}` | 旧商品条码；绑定商品默认同步 SKU 关联 | 查询已登录；写管理员 |
| GET | `/api/barcodes/resolve` | 条码/编码解析旧商品 | 已登录 |
| GET/POST | `/api/scale-devices`、`/api/products/{id}/scale-codes` | 电子秤设备与旧商品 PLU（绑定后委托 SKU 用例） | 查询已登录；写管理员 |
| POST | `/api/scale/barcodes/parse` | 电子秤条码解析 | 已登录 |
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
- 系统参数值为任意 JSON，序列化后不超过 16 KiB。`inventory.costing_method` 接受 `moving_average`、`monthly_average`、`fifo`、`specific`。`moving_average`（默认）、`fifo` 与 `specific` 已接入双端库存记账：`fifo` 入库建立成本层，出库按层序号先进先出并可为一次出库生成多条成本流水，反审核撤销原成本流水后自动回层；`specific` 在 `LedgerEntry.cost_layer_id` 指定成本层后按该层原成本出库，缺层、耗尽、负库存或指定成本均拒绝过账；单据执行请求可显式携带可选 `cost_layer_id`，Web 单据详情执行区提供成本层下拉（留空表示按仓库计价策略）。`GET /api/v2/cost-layers?warehouse_id=&sku_id=` 列出该仓该 SKU 未冲销的成本层余量（越权仓库返回 403）。`monthly_average` 的出库按当前均价暂估并标记 `is_estimated`，锁定月结时生成零数量成本调整。`fifo`/`specific` 无对应成本层的历史库存出库会被拒绝，需先完成成本层初始化。
- 计价方法变更走审批：`POST /api/costing-method-changes`（管理员，body 为 `change_kind`、`sku_id`、`target_method`、`effective_date`、`reason`）提交申请。`change_kind=request` 设置租户级或 SKU 级目标方法，`change_kind=cancel` 仅用于取消 SKU 覆盖；省略 `sku_id`/`change_kind` 的旧请求按租户级 `request` 兼容处理。`GET /api/costing-method-changes`（可选 `sku_id`、`status`、`limit`、`offset`）与 `GET /api/costing-method-changes/{id}` 查询，`POST /api/costing-method-changes/{id}/decide`（body 为 `approve`/`reason`）审批或驳回。每个（租户，范围）同时最多一条 pending，范围由租户级或 SKU 区分；生效日期不得早于今天，取消必须在该 SKU 生效日已有覆盖；批准须填审批意见且生效日期所在会计期间未结账，重复审批返回 409；审批写含变更类型与范围的 `audit_logs`。账本按单据日期择法：SKU 已批准覆盖优先于租户级已批准变更，再回退 `system_settings.inventory.costing_method` 基线；SKU 取消从其生效日起回退继承，早于生效日期的单据仍用旧方法，历史成本流水不回溯。`system_settings.inventory.costing_method` 作为基线方法仍可直接保存（期初切换）。
- 全月一次加权平均月结：`POST /api/month-end-closings`（管理员，body 为 `period`、`warehouse_id`、`sku_id`）计算月结，仅读取当期期初/入库/暂估出库流水并生成差异报告；同一期间/仓库/SKU 只允许一条活动月结。`GET /api/month-end-closings`（可选 `period`、`warehouse_id`、`sku_id`、`limit`、`offset`）与 `GET /api/month-end-closings/{id}` 查看报告。`POST /api/month-end-closings/{id}/review`、`/lock`、`/reopen`（管理员，写操作需 `Idempotency-Key`；`reopen` 必须提供 `reason`）依次完成复核、锁定与反结账。只有锁定生成零数量 `adjust` 成本流水并写入 `closing_id`；反结账在单事务内冲销流水并允许重新计算。会计期间已结账时计算/锁定/反结账返回 409，需先反结账会计期间。月结不改写原暂估出库流水；调整流水记在期间结束后的下一个自然日 00:00，不回流当期计算输入。
- 导入批次向导：`POST /api/import-batches`（管理员，`source_system`、`scope` 取 `master_data`/`opening`/`history_archive`/`running_bills`）创建批次，`GET /api/import-batches`（可选 `status`、`limit`、`offset`）与 `GET /api/import-batches/{id}` 查询。`POST /api/import-batches/{id}/rows` 追加 1–1000 行原始 JSON，`GET /api/import-batches/{id}/rows` 可按 `status` 过滤；`POST /api/import-batches/{id}/match` 执行匹配，`GET /api/import-batches/{id}/conflicts` 列出冲突及候选，`POST /api/import-batches/{id}/rows/{row_id}/confirm` 人工确认（`entity_type`、`target_id`、`reason`），`POST /api/import-batches/{id}/verify`、`GET /api/import-batches/{id}/report` 查看四项核对，`POST /api/import-batches/{id}/rollback`（`reason`）回滚未记账批次。所有写端点需管理员权限与 `Idempotency-Key`。
- 导入匹配优先复用 `external_entity_mapping` 的已确认映射；弱键按名称/规格/单位/品牌/分类加权评分，最高分低于 0.90、候选分差小于 0.10 或多候选均转人工，人工选择持久化到映射表。源行与目标单位不同且无换算关系时该行进入错误状态。来源单据按来源系统 + 单据号幂等占用，已记账单据返回冲突且不覆盖；核对报告统计总行数、匹配覆盖率、数量/金额与单据条数一致性。只有未完成状态可整批回滚，状态为 `done` 的批次只能走冲销流程。
- 所有引用在应用层或写事务内按 `tenant_id` 复查；跨租户 ID 视为不存在或校验失败。

### 库存单据反审核

`POST /api/stock-bills/{id}/reverse-execute` 必须携带 `Idempotency-Key`，无 JSON 请求体。仅管理员可调用，且仍需通过单据类型角色及源仓、目标仓、在途仓写权限校验；旧采购/销售订单自动生成的联动单据不能直接反审核。

只有 `executing`/`closed` 状态且存在未冲销过账流水的单据可反审核。单据业务月份已结账时返回 409，需先由管理员反结账；同一仓库、SKU、批次在原流水之后已有其他出库或成本调整时也返回 409，应先反审核后续单据。成功后按原流水金额精确回冲，原流水只标记冲销关系、不删除，明细执行数量与成本快照清空，单据恢复为 `approved`，并在同一事务写入 `stock_bill.reverse_execute` 审计。相同幂等键重放返回当前单据，不重复生成流水或审计。

### 旧商品与共享 goods/SKU 的双轨口径

- 多个旧商品可通过各自 SKU 绑定同一 goods，**不选主旧商品**；goods 是名称、规格、分类、单位、启停和共享参考价的唯一事实源。
- 旧商品列表/详情的 `name`、无展示别名时的 `display_name`、`specification`、`unit`、`category_id`、`active` 在存在绑定时由 goods 覆盖；goods 的 NULL 规格/分类不会回退到旧商品残留值。
- `GET /api/products/{id}` 的 `image_url` 与 `attributes.reference_purchase_price/reference_sale_price` 仍是 **legacy 商品载体字段**，不保证等于 goods 当前图片/参考价；共享口径读取 `GET /api/v2/goods/{id}`。列表按既有约定不返回图片。
- 旧商品创建 `create_shared_goods` 可选且默认 false；显式传 true 时在同事务创建 goods、默认 SKU、绑定，并把图片/参考价等带入 goods。Web 新版旧商品页可默认勾选，但 API 兼容默认值不是 true。
- 旧商品更新只有 `sync_to_goods=true` 时才同步 goods；`sync_goods_fields` 可显式指定 `name`、`unit`、`active`、`specification`、`category_id`、`image_url`、`reference_purchase_price`、`reference_sale_price`。省略字段清单时按旧商品前后差异推断。省略 `sync_to_goods` 的旧客户端保持只写旧商品的兼容行为。
- 删除旧商品需要管理员权限。若同一 goods 下还有其他旧商品绑定，只解除并停用当前旧商品，不删除/停用共享 goods/SKU；其他绑定（包括 legacy 商品已单独停用的绑定）仍保留保护。若已无其他旧商品绑定，才执行 goods 删除影响检查：零引用可 Physical 删除；有库存/单据等历史引用时 Business 停用。rename 历史别名和合并源指针等不可清空引用会阻止 Physical 删除并返回 409。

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

`POST /api/opening-initialization` 的库存行使用商品基准单位数量和基准单位成本单价；可选 `sku_id`（省略时按商品绑定解析，指定时必须与绑定一致）、`batch_no`、`expire_date` 会写入 v2 批次账本，空批次表示无批次库存；应收、应付、预收、预付金额均填写正数，方向由 `kind` 表达。每个租户只允许一次上线期初初始化：已有期初记录、库存流水、库存余额、采购单或销售单时拒绝执行。成功后在同一个事务内写期初档案、库存余额、库存流水和财务期初余额行；财务期初行不等同于完整总账。

### 食品行业可选扩展

食品扩展默认关闭，通过系统参数 `industry.food.enabled` 显式启用。食品档案使用独立表，不向通用商品主表增加批次、效期、产地或检疫字段。停用扩展后档案数据保留，重新启用后可继续维护。`track_batch`、`track_expiry`、`require_origin`、`require_quarantine` 中，批次库存与效期能力已由 v2 `stocks`/`stock_flows`、效期预警和过期拦截实现；`require_origin`、检疫流程及食品行业专用的完整合规作业仍未实现，食品档案开关本身不等于这些行业流程已启用。

## 4. 幂等语义

幂等唯一键是 `(tenant_id, idempotency_key)`，请求头长度必须为 8–128 字符。同一租户内把键复用于不同对象或不同操作会返回冲突。创建、更新、提交、审核、执行、取消、入库、出库、调整、合并和绑定重复提交不会产生重复业务记录或库存流水；0039 后部分 v2 主数据写接口保存首次响应 JSON，重放返回首次实体快照，而不是用后续修改后的实体重新生成。PostgreSQL 按租户和幂等键使用事务咨询锁串行化同键写入，SQLite 通过 `BEGIN IMMEDIATE` 达到同样效果。

分类排序请求使用 `category_id` 与 `sibling_id`，只允许交换相同父分类下相邻的节点，成功后同层按稳定顺序重新编号为 `0, 10, 20...`。同一幂等键重放只返回当前分类树，不再次移动。分类最多 16 层，禁止环；删除仅允许无子分类且未被商品、仓库或往来单位引用的空分类。

## 5. 限流与超时

| 分类 | 每分钟每 IP | 并发 | 超时 |
| --- | ---: | ---: | ---: |
| 登录 | 10 | 16 | 5s |
| 查询 | 600 | 128 | 10s |
| 写入 | 300 | 64 | 15s |

配置 Redis 时跨实例计数；Redis 建连、获取 permit 或 Lua 命令失败/超时时回退进程内限流。健康检查不受分类限流影响。
