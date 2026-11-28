# JXC 进销存脚手架

基于 Rust、Axum、PostgreSQL、Redis 和 Dioxus 的模块化单体进销存基础框架。首版覆盖租户、认证、RBAC、基础资料、采购、销售、库存闭环、事务 Outbox 和行业扩展点。

## 技术边界

- PostgreSQL 是唯一业务事实来源；Redis 只用于可选跨实例限流。
- 所有业务查询由服务端注入 `tenant_id`，前端不能指定租户。
- 数量与金额使用 `NUMERIC(18,4)` / `rust_decimal::Decimal`。
- 库存写入通过应用层用例，在短事务内锁定余额、校验非负、写台账、改单据、写 Outbox。
- 首版不包含微服务、财务总账、批次/序列号、BOM、动态插件和离线优先。

## 本地开发

### 环境

- Rust stable 1.94+（workspace 最低 1.94；SQLx 0.9.1 与 Dioxus CLI 0.7.10 均在此工具链验证）
- PostgreSQL 16+
- Redis 7+（可选；不可用时自动回退进程内限流）
- Dioxus CLI 0.7.10

### 启动

```powershell
Copy-Item .env.example .env
# 修改 .env 中的 DATABASE_URL 和 BOOTSTRAP_ADMIN_PASSWORD
$env:DATABASE_URL='postgres://jxc:change-me@127.0.0.1:5432/jxc'
$env:RUN_MIGRATIONS='true'
cargo run -p jxc-server
```

另开终端启动前端：

```powershell
cargo install dioxus-cli --version 0.7.10 --locked
Set-Location crates/web
dx serve --platform web
```

访问 `http://127.0.0.1:8080`。首次启动在空库中创建默认租户和管理员；生产环境必须通过 Compose 的独立 `migrate` 服务执行审核后的迁移。

## Docker Compose

```powershell
docker compose -f docker/compose.dev.yaml up --build
```

开发入口为 `http://localhost:8080`，API 为 `http://localhost:3000`。生产模板见 [docker/compose.prod.yaml](docker/compose.prod.yaml)，必须提供 `POSTGRES_PASSWORD` 和 `BOOTSTRAP_ADMIN_PASSWORD`。

生产服务运行在 Linux x86_64 容器中；Windows 10/11 可用于原生开发或通过 Docker Desktop/WSL2 运行容器。Windows 7 不受支持。普通 `docker compose` 不采用 `deploy.replicas`，启动生产验收栈时需显式指定 `--scale api=2 --scale web=1`；Web 双副本应通过 Swarm/Kubernetes 或前置负载均衡提供，不能把两个绑定同一主机端口的容器直接扩为两份。完整运维边界见 [运行与验收手册](docs/operations.md)。

## 验证

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
Set-Location crates/web
dx build --platform web --release
```

数据库集成测试默认忽略，必须指向数据库名包含 `_test` 的专用库：

```powershell
$env:JXC_INFRA_TEST_DATABASE_URL='postgres://postgres:postgres@127.0.0.1:5432/jxc_infra_test'
$env:JXC_TEST_DATABASE_URL='postgres://postgres:postgres@127.0.0.1:5432/jxc_test'
cargo test -p jxc-infrastructure --test postgres -- --ignored
cargo test -p jxc-server --test api_e2e -- --ignored
```

测试会重置指定数据库的 `public` schema。不要指向生产或共享开发库。

## 文档

- [架构方案](docs/architecture.md)
- [领域模型](docs/domain-model.md)
- [API 约定](docs/api.md)
- [行业扩展指南](docs/extension-guide.md)
- [运行与验收手册](docs/operations.md)
- [验收报告](docs/acceptance-report.md)
