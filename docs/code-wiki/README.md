# JXC 进销存 Code Wiki

本 Wiki 基于当前仓库源码整理，面向接手开发、架构评审、部署运维和二次扩展的读者。01–13 的主体形成于首版，文件级清单和行号可能滞后；2026-12-16 已校准迁移、库存/成本、测试、部署和 API/领域模型的关键结论。遇到具体实现与 Wiki 不一致时，以当前源码、[双引擎任务证据](../../.trae/specs/jxc-dual-engine-refactor/tasks.md) 和 [14-文档差距清单](14-文档差距清单.md#6-2026-12-16-校准结果) 为准。

JXC 是一个基于 **Rust + Axum + SQLx + Dioxus** 的模块化单体进销存系统，采用六边形（Ports & Adapters）分层，支持 **PostgreSQL 服务端形态** 和 **Windows 单机单 exe（SQLite + 内嵌 Web）形态**，具备多租户、RBAC、幂等写入、事务 Outbox、主数据/库存审计、期初初始化、批次库存、统一库存单据、预占、效期通知和行业扩展点。

## 文档导航

| 序号 | 文档 | 内容 |
| --- | --- | --- |
| 01 | [项目概览](01-项目概览.md) | 定位、技术栈、发布形态、目录结构、术语 |
| 02 | [整体架构](02-整体架构.md) | 分层模型、依赖规则、请求链路、一致性与安全边界 |
| 03 | [Crate 与模块职责](03-Crate与模块职责.md) | 7 个 crate 的文件级职责与关键入口 |
| 04 | [领域层](04-领域层.md) | 聚合、实体、值对象、状态机、领域事件、仓储端口 |
| 05 | [应用层](05-应用层.md) | 用例服务、写端口、策略端口、RBAC、错误模型 |
| 06 | [关键业务流程](06-关键业务流程.md) | 建商品、采购入库、销售出库、库存调整、Outbox、导入、期初 |
| 07 | [基础设施层](07-基础设施层.md) | PostgreSQL / SQLite 仓储与写适配器、SKU、限流、哈希 |
| 08 | [服务端 HTTP 层](08-服务端HTTP层.md) | 启动流程、组合根、配置、路由、中间件、Handler、错误映射 |
| 09 | [前端 Web 层](09-前端Web层.md) | Dioxus 应用结构、页面组件、ApiClient、状态管理 |
| 10 | [数据库设计](10-数据库设计.md) | 迁移文件、表分组、约束、索引、不可变台账 |
| 11 | [依赖关系](11-依赖关系.md) | crate 依赖图、feature 矩阵、第三方依赖用途 |
| 12 | [运行与部署](12-运行与部署.md) | 环境变量、本地开发、构建脚本、Docker、CI、运维 |
| 13 | [测试与二次开发](13-测试与二次开发.md) | 测试组织、运行方式、扩展指南、开发检查清单 |
| 14 | [文档差距清单](14-文档差距清单.md) | 0024 历史差距 + 2026-12-16 校准结果与待逐页重写范围 |

## 技术栈速览

| 维度 | 选型 |
| --- | --- |
| 语言 / 工具链 | Rust，edition 2024，resolver 3，最低 1.94 |
| HTTP 框架 | Axum 0.8，Tower / tower-http |
| 数据访问 | SQLx 0.9（PostgreSQL / SQLite） |
| 领域建模 | 强类型 ID、聚合、状态机、`rust_decimal::Decimal` |
| 前端 | Dioxus 0.7（Web / WASM） |
| 认证 | Argon2 密码哈希 + HttpOnly Session Cookie |
| 限流 | Redis 可选，失败回退进程内限流 |
| 事件 | 事务 Outbox + 至少一次投递 |
| 构建产物 | 服务端容器 或 Windows 单文件 `jxc-server.exe` |

## 快速启动

服务端形态（PostgreSQL）：

```powershell
Copy-Item .env.example .env
$env:JXC_PROFILE='server'
$env:DATABASE_URL='postgres://jxc:change-me@127.0.0.1:5432/jxc'
$env:RUN_MIGRATIONS='true'
cargo run -p jxc-server
```

前端：

```powershell
Set-Location crates/web
dx serve --platform web --package jxc-web
```

Windows 单机版（SQLite + 内嵌 Web，单文件）：

```powershell
.\scripts\build-windows-single.ps1
.\target\release\jxc-server.exe
```

详细命令与生产运维见 [运行与部署](12-运行与部署.md)。

## 阅读建议

- **第一次接触项目**：01 → 02 → 03 → 06。
- **要改业务规则**：04 → 05 → 06。
- **要接数据库 / 排查 SQL**：07 → 10。
- **要改接口或前端**：08 → 09。
- **要做行业定制**：13 的扩展章节。
