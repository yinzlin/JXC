# Docker / Compose 发布形态验证方案（待准备）

> 本文把 `acceptance-report.md` 第 16.4 节与 `tasks.md` Task 18 中 **blocked** 的 Docker 项转成可执行的准备与验收清单。**当前工作区所在机器没有 `docker` 命令，无法执行构建、Compose 启动与容器冒烟。** 报告第 7 节登记的历史镜像/Compose 证据来自另一验收环境，本工作区 `target/acceptance/` 下没有对应原始日志；因此本文是"准备方案"，不是"本轮已通过证据"。未取得下方「验收证据清单」之前，不得把 Task 18 的 Docker/Compose 项标为通过。

## 0. 需要你先准备的资源

| 编号 | 资源 | 最低要求 | 用途 |
| --- | --- | --- | --- |
| D1 | Docker Engine | ≥ 24（历史证据为 29.4.0），Linux x86_64 或 WSL2 | 构建两个镜像、运行 Compose |
| D2 | Docker Compose 插件 | v2，支持 `service_completed_successfully`、`--scale`、`config --quiet`（历史证据 v5.1.2） | 生产 Compose 的 migrate 依赖与多副本 |
| D3 | 构建资源 | 建议 ≥ 4 vCPU / 8 GiB RAM / 10 GiB 可用磁盘 | server 镜像走 Rust 编译，web 镜像走 Dioxus/wasm-bindgen |
| D4 | 网络 | 可拉取 `postgres:16-alpine`、`redis:7-alpine`、`nginx:alpine`、Rust/Dioxus 基础镜像；或已预置镜像 | 镜像构建与运行 |
| D5 | 端口 | 8080（Web）、3000（dev API）未被占用 | Compose 端口映射；生产 Compose 不暴露 3000 |
| D6 | 专用测试库原则 | 集成/性能库名含 `_test`；Compose 使用独立 project 名与卷，不复用生产数据 | 避免污染生产 |

> 本机是 Windows + Git Bash；以下命令按 Linux/WSL2 书写。若在 Windows PowerShell 执行，把 `export VAR=...` 换成 `$env:VAR='...'`，`curl` 换成 `curl.exe` 或 `Invoke-WebRequest`。**所有命令保留退出码与原始输出到 `target/acceptance/docker-verify-*.log`。**

## 1. 验收目标与判定口径

- 对应 spec：`NFR-5` 服务端交付、运行验收第 5 节（开发/生产 Compose 启动、至少两个 API 副本、live/ready、DB 停 ready=503、Redis 停仍可读写、浏览器闭环、备份恢复）。
- 对应 Task 18 TR-18.1/运行验收：镜像构建、Compose 启动、故障演练、优雅停机、备份恢复。
- **判定**：§2–§6 全部步骤无失败、§7 证据齐备 = 通过；任一失败保持 blocked 并登记。Docker 通过**不等于** k6 性能或 Win7 通过。

## 2. 前置检查与镜像构建

```bash
docker version            # 记录 Engine 版本
docker compose version    # 记录 Compose 版本
cd /e/JXC                 # 仓库根目录，Dockerfile 的 context 必须是仓库根

docker build -f docker/Dockerfile.server -t jxc-server:verify . \
  > target/acceptance/docker-verify-server-build.log 2>&1; echo $? > target/acceptance/docker-verify-server-build.exit

docker build -f docker/Dockerfile.web -t jxc-web:verify . \
  > target/acceptance/docker-verify-web-build.log 2>&1; echo $? > target/acceptance/docker-verify-web-build.exit

docker image inspect jxc-server:verify --format '{{.Id}} {{.Config.User}}'
docker image inspect jxc-web:verify --format '{{.Id}}'
```

通过标准：两个 build 退出码 0；server 镜像运行用户为 `10001`（非 root）；镜像 ID 记录入证据。CI（`.github/workflows/ci.yml` 的 `images` 作业）用 `docker/build-push-action` 构建同两个 Dockerfile，本地等价命令须与之一致。

## 3. 开发 Compose 启动与基础健康

用独立 project 名，避免与已有容器冲突：

```bash
DEV=jxc-dev-verify
docker compose -f docker/compose.dev.yaml -p "$DEV" config --quiet   # 配置校验，退出码 0

docker compose -f docker/compose.dev.yaml -p "$DEV" up -d --build \
  > target/acceptance/docker-verify-dev-up.log 2>&1; echo $? > target/acceptance/docker-verify-dev-up.exit

docker compose -f docker/compose.dev.yaml -p "$DEV" ps

curl -fsS http://127.0.0.1:3000/health/live     # 200
curl -fsS http://127.0.0.1:3000/health/ready    # 200
curl -fsS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8080/   # Web 首页 200
curl -fsS http://127.0.0.1:8080/health/ready    # nginx 代理到 API 200
```

> dev Compose 把 API 直接映射到 3000、Web 映射到 8080；Web 容器 nginx 把 `/api/` 与 `/health/*` 代理到 `api:3000`。dev Compose 中 `RUN_MIGRATIONS=true`，迁移由 API 启动执行；生产 Compose 才拆出独立 `migrate` 服务。

通过标准：`docker compose ps` 中 postgres/redis/api/web 均 healthy；live/ready 均 200；Web 首页 200。

## 4. 生产 Compose 启动与多副本

生产 Compose 要求显式密码与独立 project 名；`migrate` 服务先于 API 完成（`service_completed_successfully`），API 声明 2 副本、`RUN_MIGRATIONS=false`：

```bash
PROD=jxc-prod-verify
export POSTGRES_PASSWORD='verify-only-password'
export BOOTSTRAP_ADMIN_PASSWORD='verify-only-admin-password'
export FRONTEND_ORIGIN='http://127.0.0.1:8080'
export COOKIE_SECURE='false'          # 仅验证用；生产应 true + HTTPS

docker compose -f docker/compose.prod.yaml -p "$PROD" config --quiet
docker compose -f docker/compose.prod.yaml -p "$PROD" up -d --build --scale api=2 --scale web=1 \
  > target/acceptance/docker-verify-prod-up.log 2>&1; echo $? > target/acceptance/docker-verify-prod-up.exit

docker compose -f docker/compose.prod.yaml -p "$PROD" ps   # api 应为 2 个 healthy，migrate 已退出 0
curl -fsS http://127.0.0.1:8080/health/live      # 经 nginx 代理 200
curl -fsS http://127.0.0.1:8080/health/ready     # 经 nginx 代理 200
```

> 生产 Compose **未把 API 映射到宿主机 3000**，只能经 8080 的 nginx 代理访问 API；下面的故障演练统一用 dev Compose 的 project（`jxc-dev-verify`），与报告第 7 节历史证据的取法一致，不要为演练改动生产 Compose 端口。

### 4.1 数据库停机 → ready=503（dev project）

```bash
DEV=jxc-dev-verify
docker compose -f docker/compose.dev.yaml -p "$DEV" stop postgres
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:3000/health/ready   # 期望 503
docker compose -f docker/compose.dev.yaml -p "$DEV" start postgres
curl -fsS http://127.0.0.1:3000/health/ready                                  # 恢复后 200
```

### 4.2 Redis 停机降级（dev project）

```bash
DEV=jxc-dev-verify
docker compose -f docker/compose.dev.yaml -p "$DEV" stop redis
# 在 Redis 停机期间跑一次真实 API 闭环：登录 → 建商品 → 采购入库 → 销售出库 → 查询库存
# 重点：同键 Idempotency-Key 重放返回同一单据/余额；库存台账与余额一致
docker compose -f docker/compose.dev.yaml -p "$DEV" start redis
docker compose -f docker/compose.dev.yaml -p "$DEV" ps     # 确认 Redis 恢复 healthy
```

通过标准：Redis 停机期间所有核心写请求 200；重放不产生重复单据/流水；余额与台账一致（历史证据：余额 `6.0000`、台账恰好两条）。

### 4.3 优雅停机（dev project）

```bash
DEV=jxc-dev-verify
docker compose -f docker/compose.dev.yaml -p "$DEV" stop api
# 记录退出码；期望 SIGTERM 后进程退出码 0（优雅停机）
```

### 4.4 浏览器闭环（可选但与报告第 5 节对应）

若具备浏览器工具，走一遍：登录 → 基础资料 → 采购入库 → 销售出库 → 库存查询 → 退出，经 `http://127.0.0.1:8080`（Web 容器）。无浏览器工具时如实登记"未在本轮执行"，不要以 curl OK 替代浏览器证据。

## 5. 生产形态备份恢复演练

历史证据在独立库用 `pg_dump -Fc` 恢复到临时库，逐表核对行数与 SHA-256。复验步骤（在 dev project 的 postgres 上做即可）：

```bash
DEV=jxc-dev-verify
docker compose -f docker/compose.dev.yaml -p "$DEV" exec -T postgres \
  pg_dump -U jxc -Fc jxc > target/acceptance/docker-verify-backup.dump

# 恢复到独立临时库（库名含 _test/restore，不得覆盖 jxc 业务库）
docker compose -f docker/compose.dev.yaml -p "$DEV" exec -T postgres \
  createdb -U jxc jxc_restore_verify
docker compose -f docker/compose.dev.yaml -p "$DEV" exec -T postgres \
  pg_restore -U jxc -d jxc_restore_verify < target/acceptance/docker-verify-backup.dump

# 逐表对比行数/摘要，记录到 docker-verify-restore.txt
```

通过标准：业务表与 v2 库存表（含 `stocks`/`stock_flows`/`stock_cost_flows`、`idempotency_records`、`outbox_events`）行数与内容摘要一致；恢复后 API 健康。

## 6. 清理

```bash
docker compose -f docker/compose.dev.yaml -p jxc-dev-verify down -v
docker compose -f docker/compose.prod.yaml -p jxc-prod-verify down -v
```

确认无残留容器/卷影响后续发布；保留日志与摘要文件作为证据。

## 7. 验收证据清单（逐条留档，缺项即 blocked）

| 编号 | 证据 | 命令/产出 | 通过标准 |
| --- | --- | --- | --- |
| C1 | Docker/Compose 版本 | `docker version` / `docker compose version` | 满足 D1/D2；记录实际版本 |
| C2 | server 镜像构建 | `docker-verify-server-build.log` + `.exit` | 退出码 0；镜像 ID 已记录 |
| C3 | web 镜像构建 | `docker-verify-web-build.log` + `.exit` | 退出码 0；镜像 ID 已记录 |
| C4 | 配置校验 | `config --quiet` | 退出码 0 |
| C5 | 开发 Compose | `docker-verify-dev-up.log` + `.exit` + `ps` | 四服务 healthy；live/ready/Web 200 |
| C6 | 生产 Compose 双副本 | `docker-verify-prod-up.log` + `ps` | api 两副本 healthy；migrate 完成后启动 |
| C7 | DB 停机 | ready 探测输出 | 停 DB 后 ready=503，恢复后 200 |
| C8 | Redis 停机 | 停机期间 API 输出 | 写请求 200、同键重放无重复、台账一致 |
| C9 | 优雅停机 | `stop api` 退出码 | SIGTERM 退出码 0 |
| C10 | 浏览器闭环 | 截图/录屏或"未执行"登记 | 走通则记录证据；未执行则如实标注 |
| C11 | 备份恢复 | `docker-verify-backup.dump`、`docker-verify-restore.txt` | 逐表行数/摘要一致，API 健康 |
| C12 | 清理 | `down -v` 后 `docker ps -a` | 无残留验证容器/卷 |

## 8. 完成后的登记动作

1. 更新 `acceptance-report.md` 第 16.4 节 Docker 项：从 blocked 改为通过，填 C1–C12 路径与版本/镜像 ID。
2. 更新 `tasks.md` Task 18 状态说明：移除"本机无 docker"阻塞描述；若 k6/Win7 仍未完成，Task 18 保持 `in_progress` 直至全部清零。
3. 若生产 Compose 的端口/环境变量有调整（如临时端口映射），同步更新 `docs/operations.md` 与 `docker/compose.prod.yaml` 注释，不要留下仅用于演练的配置。
