# Windows 7 SP1 x64 实机验证方案（已通过，用户确认）

> 本文是把 `acceptance-report.md` 与 `tasks.md` Task 17 / TR-17.2、spec `AC-17`、`NFR-6`、`NFR-8` 的 Win7 项转成可执行的准备与验收清单。
>
> **当前状态（2026-12-20）：Win7 实机验收已通过。** 用户确认 Win7 实机验收已在另一台 Win7 SP1 x64 真机实测通过，覆盖 AC-17 / NFR-6 / NFR-8 规定的单 exe 启动、登录、至少一次入库、一次出库、重启后数据可读及浏览器核心流程。按用户选定的"按用户确认登记"口径，AC-17 / Task 17 / TR-17.2 均记为通过。
>
> **证据口径**：下方「验收证据清单」（E1–E12）是验收时应留存的条目清单；原始证据（系统版本、补丁、浏览器、exe SHA-256、PE 检查、操作日志/截图）由用户方离线留存，本仓库不虚构具体数值或哈希。若后续需要对外出具正式证据包，按 §5 清单补齐后归档。本文保留 §2–§6 的构建、PE 检查、部署与验收步骤，作为可复现的作业指引。

## 0. 验收所需资源（本次已由外部真机满足）

| 编号 | 资源 | 最低要求 | 用途 | 缺失影响 |
| --- | --- | --- | --- | --- |
| R1 | Windows 7 SP1 x64 实机或专用 VM | 版本 6.1.7601 SP1，x64；可快照/可联网或可离线拷贝文件 | 真正跑单 exe，完成登录/入库/出库/重启/查询 | 无实机则 TR-17.2 永远 blocked |
| R2 | Win7 可用浏览器 | Firefox ESR 115（最后一个支持 Win7 的 ESR）或 Supermium；需能加载 WASM/ES2020 前端 | `NFR-8` 核心 Web 流程走查 | 只验证 API、不验证浏览器则 NFR-8 不达标 |
| R3 | 构建机工具链 | Windows x64 + VS 2022 "使用 C++ 的桌面开发"（含 MSVC x64、Windows SDK）+ `rustup toolchain install nightly` + `rustup component add rust-src`；能访问 crates.io | 用 `target=x86_64-win7-windows-msvc` 与 `-Z build-std` 编出 Tier 3 目标二进制 | 无工具链则无法产出 Win7 目标 exe，静态 CRT 也无从验证 |
| R4 | PE 导入表检查工具 | VS 开发者命令行里的 `dumpbin.exe`（随 R3 自动具备），或 `llvm-readobj` | 跑 `scripts/check-win7-imports.ps1`，核对是否引入 Win8+ API / CRT DLL | 无工具则只能靠实机"能启动"间接判断，AC-17 的 PE 条件无直接证据 |
| R5 | 部署机运行时前提确认 | 确认目标机**不需要** PostgreSQL、Redis、WebView2、VC++ 运行库；允许本地 HTTP（127.0.0.1:3000）或自签/内网 HTTPS | 验证 NFR-5/NFR-6 的"单文件无额外运行时" | 若依赖 UCRT/VCRUNTIME，则违反 NFR-5，必须回到构建配置修复而不是放宽验收 |
| R6 | 管理员权限 | 目标机可创建目录、监听本地端口、运行 unsigned exe | 安装、启动、重启服务 | 无权限则无法完成重启持久化验证 |

> 浏览器授权与"是否同时要求 x86"是 spec 的 Open Questions。本方案按 x64 必验、x86 可选；浏览器默认Firefox ESR 115 或 Supermium，若你指定其他浏览器，把 R2 的"可用清单"更新后再执行 §4。

## 1. 验收目标与判定口径

对应 spec：

- **AC-17 / NFR-6**：Win7 SP1 x64 上单 exe 实际启动、登录、至少一次入库、一次出库、重启后数据可读；若需 KB2533623 等补丁，必须写进发布说明并尽量消除前提。
- **NFR-5**：单机形态只分发一个含 Web 资源的 exe，不装 PostgreSQL/Redis/WebView2/额外运行时；数据库与备份文件不是嵌入资源。
- **NFR-8**：在 Win7 可用浏览器上完成核心流程；若现代前端产物跑不起来，须给出已验证的兼容方案并写明浏览器前提。
- **TR-17.2**：留存系统版本、补丁列表、浏览器、二进制哈希、操作日志/截图。

判定：全部 §5 证据齐备且 §4 步骤无失败 = 通过；任一环节失败则登记失败项，不得用"在 Win10 上跑过""编译成功"替代。**本次（2026-12-20）由用户确认外部 Win7 真机实测通过，按"按用户确认登记"口径判定为通过；原始 E1–E12 证据由用户方留存。**

## 2. 构建侧准备（在 R3 构建机完成，不在 Win7 上做）

### 2.1 前置检查

```powershell
# 在仓库根目录 E:\JXC 执行
rustup toolchain list                     # 需要 nightly-x86_64-pc-windows-msvc
rustup component list --toolchain nightly-x86_64-pc-windows-msvc --installed | findstr rust-src
where cl                                  # 需 MSVC 编译器（先在 VS Developer PowerShell 中）
where link.exe
where dumpbin                             # 供 §2.3 使用
```

若缺 nightly / rust-src：`rustup toolchain install nightly-x86_64-pc-windows-msvc` 与 `rustup component add rust-src --toolchain nightly-x86_64-pc-windows-msvc`。Win7 目标是 Tier 3，脚本用 `-Z build-std` 自行编标准库；目标规格见 spec 引用的 Rust 平台支持说明（最后已知可构建 host tools 的版本为 1.91.0，若 nightly 编不过，固定到可工作的 nightly 并把版本号记入证据）。

### 2.2 构建 Web 与 Win7 二进制

```powershell
# 1) 先生成内嵌 Web 资源
Set-Location E:\JXC\crates\web
dx build --platform web --release --package jxc-web
Set-Location E:\JXC

# 2) 构建 Win7 x64 目标（脚本内部：VS DevShell + link.exe + RUSTFLAGS=-C target-feature=+crt-static）
.\scripts\build-win7-x64.ps1 -Release
# 产物：target\x86_64-win7-windows-msvc\release\jxc-server.exe
```

`build-win7-x64.ps1` 已设置 `$env:RUSTFLAGS = '-C target-feature=+crt-static'`，目的是静态 CRT、避免目标机安装 VC++ Redistributable / UCRT。若构建失败，把完整 stderr 留存，先修工具链再重试；**不要改用 `x86_64-pc-windows-msvc` 产物冒充 Win7 目标**。

### 2.3 PE 导入表检查（必须在拷贝前做）

```powershell
.\scripts\check-win7-imports.ps1 -Binary .\target\x86_64-win7-windows-msvc\release\jxc-server.exe
```

- 脚本列出完整 `dumpbin /imports`，并对 `GetSystemTimePreciseAsFileTime`、`WaitOnAddress`、`CreateFile2`、`GetLogicalProcessorInformationEx` 等 Win8+ 常见 API 命中时 `exit 2` 告警。
- **命中不等于自动失败**：按脚本注释逐条人工核对目标系统最低版本与延迟加载路径，在 §5 表格登记结论。
- 静态 CRT 构建**不应**出现 `VCRUNTIME140.dll` 或 `api-ms-win-crt-*.dll`；若出现，说明没用上静态 CRT，回到 §2.2 修构建，**不要通过安装运行库放宽**。
- 脚本只是 triage，不是兼容性证明；完整导入表仍需人工过一遍，最终以 §4 实机为准。

### 2.4 打包与哈希

```powershell
$bin = 'E:\JXC\target\x86_64-win7-windows-msvc\release\jxc-server.exe'
Get-FileHash $bin -Algorithm SHA256
# 建议使用独立干净目录，只放 exe 与必要 README，不放 .env / 数据库 / 其它 DLL
```

把 exe 与 SHA-256 值一起交给 Win7 机（U 盘/内网共享均可）。**不要携带 `.env`**：单 exe 默认 profile 在仅编译 `sqlite,embedded-web` 时为 `windows-single`，会读 exe 同目录的 `jxc.db`；携带 `.env` 可能把 profile 覆盖成 `server` 导致启动失败。

## 3. Win7 目标机准备与部署

1. 新建独立目录，例如 `C:\JXC-Win7\`，只放 `jxc-server.exe`（及可选的说明文本）。确认同目录没有 `jxc.db`、`.env` 残留，模拟首次安装。
2. 记录系统信息（§5 证据 E1）：`winver`、`systeminfo`，确认 `OS Name=Microsoft Windows 7 ... Service Pack 1`、`System Type=x64-based PC`。
3. 记录已装补丁：`wmic qfe list brief` 或 `systeminfo | findstr /B /C:"KB"`。若 PE 检查或启动报错指向 KB2533623（GetSystemTimePreciseAsFileTime 等），先在**隔离测试机**安装该补丁再重试，并把"需要补丁"写进发布说明（NFR-6 允许但要求明示）。
4. 启动应用（保持默认环境变量，验证"双击/命令行即启动"的默认路径）：

```cmd
cd /d C:\JXC-Win7
jxc-server.exe
```

   期望：进程不退出；日志显示 SQLite + embedded-web；监听 `127.0.0.1:3000`（默认）。若一闪而过，先确认没有继承 `JXC_PROFILE=server` / `DATABASE_URL` / `SQLITE_PATH` 等环境变量。

5. 新开一个命令行做健康探测（可用 curl 或 PowerShell `Invoke-WebRequest`）：

```powershell
Invoke-WebRequest http://127.0.0.1:3000/health/ready -UseBasicParsing   # 200 {"status":"ready"}
Invoke-WebRequest http://127.0.0.1:3000/                              # 200 HTML
Invoke-WebRequest http://127.0.0.1:3000/products                      # 200 HTML（SPA fallback）
Test-Path C:\JXC-Win7\jxc.db                                          # True（数据库建在 exe 同目录）
```

6. 确认**无额外运行时**：在目标机"程序和功能"里确认未装 PostgreSQL/Redis/WebView2/VC++ Redistributable（若 PE 检查为静态 CRT 应不需要）。如确需某运行库，记作失败项并回到 §2.2 修构建配置。

## 4. 实机验收步骤（AC-17 / NFR-6 / NFR-8）

> 首次启动会自动引导管理员账号。默认凭据在干净目录首次运行时生成；如部署脚本提供初始凭据文件，按 `deploy/windows/README.md` 的流程首次登录后立即改密，并把初始凭据文件删除。执行时把每一步的 HTTP 状态与关键响应体存成截图/文本，命名 `win7-step-N-*`。

### 4.1 浏览器核心流程（NFR-8，R2 必备）

| 步骤 | 操作 | 期望 |
| --- | --- | --- |
| W1 | 打开 `http://127.0.0.1:3000/`，用 Firefox ESR 115 / Supermium 加载 | 登录页渲染，JS/WASM 均 200，浏览器控制台无未捕获异常 |
| W2 | 管理员登录 | 进入应用壳，侧栏与业务菜单可见 |
| W3 | 基础资料 → 新建仓库 `WIN7-WH`、商品 `WIN7-P` | 创建成功，列表可搜索到 |
| W4 | 采购入库：新建采购单 → 选 SKU/仓库/数量 → 提交 → 审核 → 执行 | 单据 `closed`，库存余额新增对应数量，`/api/v2/stocks` 有值 |
| W5 | 销售出库：新建销售单 → 数量 ≤ 入库量 → 提交 → 审核 → 执行 | 单据 `closed`，库存余额减少，`/api/v2/stock-flows` 出现出库流水且 `quantity_after >= 0` |
| W6 | 库存查询页查看余额与台账 | 数值与 W4/W5 一致 |
| W7 | 退出登录 | 回到登录页，刷新后需重新登录 |

若 W1 因浏览器不支持 WASM/ES 特性失败：按 NFR-8 记录具体报错，尝试另一款 R2 浏览器；仍失败则 NFR-8 判不通过，须提供并验证兼容方案（例如更换目标浏览器版本），不得以"API 都通过"替代。

### 4.2 API 等价快速核对（可与 §4.1 并行，便于留痕）

用同一会话 Cookie 逐个请求，记录状态码与 `data`：

```powershell
$base = 'http://127.0.0.1:3000'
$s = [Microsoft.PowerShell.Commands.WebRequestSession]::new()
Invoke-RestMethod "$base/api/auth/login" -Method Post -WebSession $s `
  -ContentType 'application/json' `
  -Body '{"username":"admin","password":"<首次启动生成的密码>"}'
Invoke-RestMethod "$base/api/auth/permissions" -WebSession $s          # data.manage_master_data = true
Invoke-RestMethod "$base/api/v2/stocks?warehouse_id=<WIN7-WH 的 id>" -WebSession $s  # 含入库/出库后余额
Invoke-RestMethod "$base/api/v2/stock-flows?limit=50" -WebSession $s    # 含 purchase/sale 流水
```

### 4.3 重启持久化（TR-17.1 在 Win7 上复验）

1. 正常结束进程（发 `Ctrl+C` 或关闭窗口；不要用 `taskkill /F` 强杀，否则无法观察优雅停机）。
2. 重新执行 `jxc-server.exe`，用同一目录同一密码登录。
3. 查询仓库 `WIN7-WH`、商品 `WIN7-P`、库存余额与流水，应与重启前一致；浏览器重复 W6 能看到同样结果。
4. 记录 `jxc.db` 的 SHA-256（重启前后文件内容可能变化，重点是数据可读且一致）。

## 5. 验收证据清单（逐条留档，缺项即 blocked）

| 编号 | 证据 | 来源 | 通过标准 |
| --- | --- | --- | --- |
| E1 | 系统版本/架构/SP | `winver`、`systeminfo` 截图或文本 | 6.1.7601、Service Pack 1、x64 |
| E2 | 补丁列表 | `wmic qfe list brief` 输出 | 列出实际补丁；记录是否需 KB2533623 及结论 |
| E3 | 浏览器版本与授权说明 | 浏览器"关于"页截图 | 明确品牌/版本，且在 R2 支持清单内 |
| E4 | 二进制 SHA-256 | Win7 机上 `Get-FileHash jxc-server.exe -Algorithm SHA256` | 与 §2.4 构建侧哈希逐字符一致 |
| E5 | PE 导入表检查报告 | `check-win7-imports.ps1` 完整输出 + 人工核对结论 | 命中项逐条有结论；无未解释的 Win8+ API；无 VCRUNTIME/UCRT 依赖 |
| E6 | 启动与就绪 | §3 步骤 4/5 输出截图，含 `jxc.db` 生成 | ready=200、首页/SPA=200、数据库同目录生成 |
| E7 | 无额外运行时 | "程序和功能"截图/文本 | 未安装 PostgreSQL/Redis/WebView2/VC++ Redistributable；否则记失败 |
| E8 | 浏览器核心流程 | W1–W7 截图/录像与控制台 | 登录、入库、出库、查询、退出全通过，无 console error |
| E9 | API 等价核对 | §4.2 命令输出 | 权限、库存余额、流水返回符合预期 |
| E10 | 重启持久化 | §4.3 重启前后查询截图 | 仓库/商品/余额/流水一致，重新登录成功 |
| E11 | 应用日志 | exe 标准输出/错误输出重定向文件 | 无 panic/未处理错误；记录关键请求 |
| E12 | 失败项与处置 | 本方案 §6 记录表 | 每个失败项有原因与处置/转交结论 |

## 6. 失败与升级路径

| 现象 | 优先处置 | 若仍失败 |
| --- | --- | --- |
| 双击一闪而过 | 清 `JXC_PROFILE`/`DATABASE_URL`/`SQLITE_PATH` 环境变量，确认默认 profile=windows-single | 记录 stdout/stderr，回到构建侧核查 |
| 启动报缺 DLL | 检查是否用了 §2.2 静态 CRT 构建；看 E5 是否有 VCRUNTIME/UCRT | 修构建配置重编；不要靠安装运行库通过 |
| 启动报 API 不存在（如 `GetSystemTimePreciseAsFileTime`） | 在隔离机验证 KB2533623，写明前提 | 换用不触发该 API 的依赖/工具链重编 |
| 浏览器白屏/WASM 报错 | 换 R2 中另一款浏览器；查 console 具体报错 | NFR-8 判不通过，提交兼容方案后再验 |
| 入库/出库无库存变化 | 对照 §4.2 API 直接调用，区分前端与后端问题 | 记 E12，交研发定位后再验 |

## 7. 完成后的登记动作（2026-12-20 已执行）

用户确认 Win7 实机通过后已完成：

1. ✅ `acceptance-report.md` 第 16.4 节 Win7 项由 blocked 改为通过，第 16.3 节 AC-17 状态改为通过（按用户确认登记，原始证据用户方留存）。
2. ✅ `tasks.md` Task 17 状态改为 `completed`，登记 TR-17.2 用户确认真机通过证据。
3. ✅ 同步更新 `README.md`、`docs/operations.md`、`docs/code-wiki/` 中的 Win7 过时结论（由"未验收/不支持"改为"已实测通过"）。
4. 若后续发现需要 KB2533623 等补丁或限定浏览器，再同步更新 `docs/operations.md`、`deploy/windows/README.md` 与发布说明的前提条件章节；如需重新打包（哈希会变化），按真实发布流程重跑 §2.3/§2.4 与 §16.2 的干净目录冒烟。
