# Docker / Compose 验证准备清单

本清单摘自 `docs/verification-docker.md` 第 0 节，供准备环境时逐项勾选。当前工作区机器没有 docker 命令，无法执行镜像构建、Compose 启动与容器冒烟；Docker 项保持 blocked。六项全部就绪并取得 C1–C12 证据前，不得把 Task 18 的 Docker/Compose 项标为通过。

## 六项准备资源

D1 Docker Engine：≥ 24（历史证据 29.4.0），Linux x86_64 或 WSL2。用途：构建两个镜像、运行 Compose。

D2 Docker Compose 插件：v2，支持 service_completed_successfully、--scale、config --quiet（历史证据 v5.1.2）。用途：生产 Compose 的 migrate 依赖与多副本。

D3 构建资源：建议 ≥ 4 vCPU / 8 GiB RAM / 10 GiB 可用磁盘。用途：server 镜像走 Rust 编译，web 镜像走 Dioxus / wasm-bindgen。

D4 网络：可拉取 postgres:16-alpine、redis:7-alpine、nginx:alpine 与 Rust / Dioxus 基础镜像；或已预置镜像。用途：镜像构建与运行。

D5 端口：8080（Web）、3000（dev API）未被占用。用途：Compose 端口映射；生产 Compose 不暴露 3000。

D6 专用测试库原则：集成/性能库名含 _test；Compose 使用独立 project 名与卷，不复用生产数据。用途：避免污染生产。

## 环境备注

本机是 Windows + Git Bash；命令按 Linux / WSL2 书写。若在 Windows PowerShell 执行，把 export VAR=... 换成 $env:VAR='...'，curl 换成 curl.exe 或 Invoke-WebRequest。所有命令保留退出码与原始输出到 target/acceptance/docker-verify-*.log。

## 就绪后门禁

六项就绪后仍需取得 C1–C12 证据才算通过：Docker/Compose 版本、两个镜像构建、配置校验、开发 Compose 四服务 healthy、生产 Compose 双副本、停 DB 后 ready=503、停 Redis 仍可读写、优雅停机、浏览器闭环、备份恢复逐表核对、清理无残留。Docker 通过不等于 k6 性能或 Win7 通过。

## 完成登记

把验收报告第 16.4 节 Docker 项从 blocked 改为通过并填 C1–C12 路径与版本/镜像 ID；更新任务队列 Task 18 状态说明，若 k6 / Win7 仍未完成则 Task 18 保持 in_progress；若生产 Compose 端口或环境变量有调整，同步更新运维文档与 compose.prod.yaml 注释。
