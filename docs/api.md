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
| GET | `/api/inventory/balances` | 库存余额分页 | 已登录 |
| GET | `/api/inventory/movements` | 库存台账分页 | 已登录 |
| POST | `/api/inventory/adjustments` | 正/负向库存调整 | 仓库/管理员 |
| GET | `/health/live` | 存活检查 | 匿名 |
| GET | `/health/ready` | 数据库就绪检查 | 匿名 |

## 3. 扩展元数据

商品创建/更新、采购/销售创建支持 `metadata`。省略或传 `null` 时使用 `{}`。只接受 JSON 对象，序列化后不超过 16 KiB；数据库也有相同 CHECK 约束。核心字段不能被 metadata 覆盖。

## 4. 幂等语义

幂等唯一键是 `(tenant_id, idempotency_key)`。同一租户内把键复用于不同对象或不同操作会返回冲突。创建、入库、出库和调整重复提交不会产生重复业务记录或库存流水。状态类操作重复提交可能返回状态冲突，但不会覆盖已提交状态。

## 5. 限流与超时

| 分类 | 每分钟每 IP | 并发 | 超时 |
| --- | ---: | ---: | ---: |
| 登录 | 10 | 16 | 5s |
| 查询 | 600 | 128 | 10s |
| 写入 | 300 | 64 | 15s |

配置 Redis 时跨实例计数；Redis 建连、获取 permit 或 Lua 命令失败/超时时回退进程内限流。健康检查不受分类限流影响。
