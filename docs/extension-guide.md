# 行业扩展指南

首版使用编译期扩展 crate，不提供动态插件、WASM 规则运行时或跨租户自定义代码执行。

## 1. 创建扩展 crate

在 `extensions/<industry>/Cargo.toml` 中依赖 `jxc-application`、`jxc-domain` 和 `async-trait`，并把 crate 加入根 `Cargo.toml` 的 workspace members。扩展可以独立测试；需要部署时在 `crates/server` 中显式依赖并在 `main.rs` 组装。

允许的扩展方式：

- 实现应用层策略端口。
- 实现领域事件处理器。
- 通过应用层新增用例。
- 通过正式行业扩展表保存行业属性。

禁止扩展直接修改库存表、绕过应用层事务或修改其他模块聚合。

## 2. 策略端口

| 端口 | 默认实现 | 用途 |
| --- | --- | --- |
| `DocumentNumberGenerator` | `DefaultDocumentNumberGenerator` | 租户内采购/销售单号 |
| `PriceStrategy` | `DefaultPriceStrategy` | 单据价格解析与行业定价 |
| `InventoryValuationStrategy` | `DefaultInventoryValuationStrategy` | 精确数量 × 单位成本 |
| `MasterDataValidationPort` | 仓储校验接口 | 商品、仓库、往来单位有效性校验 |

默认价格策略只接受非负 `Decimal`；行业实现可以读取正式扩展表、客户等级或其他领域数据，但不能把浮点金额带回核心。默认库存计价仅提供乘法扩展点；v2 账本已实现移动加权平均、尾差、退货来源成本覆盖、FIFO 建层/跨层出库/调拨拆层、个别计价按指定层出库，以及全月一次加权平均月结（暂估出库、锁定差异、反结账冲销），成本自动重算仍未实现。

组装示例：

```rust
let pricing: Arc<dyn PriceStrategy> = Arc::new(MyIndustryPricing);
let service = PurchaseService::new(/* repositories, writer, numbers */, pricing);
```

## 3. 领域事件

事件名和 payload 定义在 `jxc-domain::DomainEvent`：

- `purchase_order.created`
- `purchase.received`
- `sales_order.created`
- `sales.shipped`
- `stock.adjusted`

处理器实现：

```rust
#[async_trait]
impl DomainEventHandler for MyHandler {
    fn supports(&self, event_name: &str) -> bool {
        event_name == "sales.shipped"
    }

    async fn handle(&self, event: &DomainEvent, event_id: &str) -> Result<(), AppError> {
        // 只做行业侧处理；按 event_id 幂等
        Ok(())
    }
}
```

在 `spawn_outbox_dispatcher` 的 handler 列表中注册。`extensions/sample-industry` 提供 `SalesShippedTracingHandler`，记录租户、订单、明细数量和事件 ID。

## 4. 至少一次与幂等

Outbox 与业务同事务写入，后台每秒批量获取最多 100 条待处理事件。失败事件增加 attempts，达到 10 次后不再自动重试。成功事件写入 `outbox_processed_events` 并标记 processed。

多实例或处理成功后确认前崩溃都可能造成重复投递。处理器必须：

1. 用 `event_id` 建立行业侧唯一键或处理记录。
2. 将行业副作用与处理记录放在同一事务（如果使用独立数据库）。
3. 成功后提交，再允许 Outbox 确认。
4. 对外部系统使用稳定幂等键，并设置超时与有限重试。

只写日志的处理器天然可重复；写外部订单、消息或账务的处理器不能假设恰好一次。

## 5. 正式行业扩展表约定

- 行业专属字段必须定义在独立扩展表中，并使用 `tenant_id` 和业务实体 ID 建立关联，例如 `food_product_profiles`。
- 扩展表使用正式列、数据库 CHECK 约束、外键和索引；需要筛选或统计的字段应建立索引。
- 扩展通过租户级系统参数开关控制，不向通用主数据表添加行业字段，也不使用通用 metadata 字段。
- 核心数量、金额、租户、状态和库存字段只能由底座管理；扩展表不得绕过应用层事务。
- 扩展表结构变更通过新的数据库迁移版本化，历史迁移文件保持不变。

## 6. 测试建议

每个扩展至少覆盖：支持事件过滤、正常 payload、无效 payload、重复事件 ID、外部失败重试、租户隔离和核心库存不被修改。扩展开关应通过编译组合显式控制，不在生产环境动态加载未审核代码。
