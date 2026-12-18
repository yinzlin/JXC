# Windows 7 SP1 x64 实机验证方案

本文档把验收报告第 16.4 节与任务队列 Task 17 / TR-17.2、规格 AC-17 / NFR-6 / NFR-8 中处于 blocked 状态的 Win7 项，转成可执行的准备与验收清单。当前本机没有 Win7 实机或专用 VM、没有 Win7 浏览器授权环境、没有 dumpbin / PE 工具链，因此本文是准备方案，不是已通过证据。未取得证据清单全部条目之前，不得把 AC-17 / Task 17 标为 completed，也不得对外宣称已验证支持 Win7。

## 一、需要先行准备的资源

| 编号 | 资源 | 最低要求 | 用途 | 缺失影响 |
| --- | --- | --- | --- | --- |
| R1 | Windows 7 SP1 x64 实机或专用 VM | 版本 6.1.7601 SP1，x64；可快照、可联网或可离线拷贝文件 | 真正跑单 exe，完成登录、入库、出库、重启、查询 | 无实机则 TR-17.2 永远 blocked |
| R2 | Win7 可用浏览器 | Firefox ESR 115 或 Supermium；需能加载 WASM / ES2020 前端 | NFR-8 核心 Web 流程走查 | 只验证 API、不验证浏览器则 NFR-8 不达标 |
| R3 | 构建机工具链 | Windows x64 + VS 2022「使用 C++ 的桌面开发」（含 MSVC x64、Windows SDK）+ nightly Rust + rust-src | 用 x86_64-win7-windows-msvc 目标与 build-std 编出 Tier 3 目标二进制 | 无工具链则无法产出 Win7 目标 exe，静态 CRT 也无从验证 |
| R4 | PE 导入表检查工具 | VS 开发者命令行里的 dumpbin.exe（随 R3 具备），或 llvm-readobj | 跑 check-win7-imports.ps1，核对是否引入 Win8+ API / CRT DLL | 无工具则只能靠实机启动间接判断，AC-17 的 PE 条件无直接证据 |
| R5 | 部署机运行时前提确认 | 确认目标机不需要 PostgreSQL、Redis、WebView2、VC++ 运行库；允许本地 HTTP（127.0.0.1:3000）或内网 HTTPS | 验证 NFR-5 / NFR-6 的单文件无额外运行时 | 若依赖 UCRT / VCRUNTIME，则违反 NFR-5，必须回到构建配置修复而不是放宽验收 |
| R6 | 管理员权限 | 目标机可创建目录、监听本地端口、运行 unsigned exe | 安装、启动、重启服务 | 无权限则无法完成重启持久化验证 |

浏览器授权与是否同时要求 x86 是规格的开放问题。本方案按 x64 必验、x86 可选；浏览器默认 Firefox ESR 115 或 Supermium，若指定其他浏览器，更新 R2 的可用清单后再执行实机验收。

## 二、验收目标与判定口径

对应规格：AC-17 / NFR-6 要求 Win7 SP1 x64 上单 exe 实际启动、登录、至少一次入库、一次出库、重启后数据可读；若需 KB2533623 等补丁，必须写进发布说明并尽量消除前提。NFR-5 要求单机形态只分发一个含 Web 资源的 exe，不装 PostgreSQL、Redis、WebView2 或额外运行时；数据库与备份文件不是嵌入资源。NFR-8 要求在 Win7 可用浏览器上完成核心流程；若现代前端产物跑不起来，须给出已验证的兼容方案并写明浏览器前提。TR-17.2 要求留存系统版本、补丁列表、浏览器、二进制哈希、操作日志或截图。

判定：证据清单全部齐备且实机步骤无失败即为通过；任一环节失败则保持 blocked 并登记失败项，不得用在 Win10 上跑过或编译成功替代。

## 三、构建侧准备

在构建机完成，不在 Win7 上做。

前置检查命令：rustup toolchain list 需 nightly-x86_64-pc-windows-msvc；rustup component list --toolchain nightly-x86_64-pc-windows-msvc --installed 需包含 rust-src；where cl 需 MSVC 编译器（先在 VS Developer PowerShell 中）；where link.exe；where dumpbin 供 PE 检查使用。若缺 nightly / rust-src，执行 rustup toolchain install nightly-x86_64-pc-windows-msvc 与 rustup component add rust-src --toolchain nightly-x86_64-pc-windows-msvc。Win7 目标是 Tier 3，脚本用 -Z build-std 自行编标准库；规格引用 Rust 平台支持说明，最后已知可构建 host tools 的版本为 1.91.0，若 nightly 编不过，固定到可工作的 nightly 并把版本号记入证据。

构建 Web 与 Win7 二进制：先在 crates/web 目录执行 dx build --platform web --release --package jxc-web，再在仓库根执行 .\scripts\build-win7-x64.ps1 -Release，产物为 target\x86_64-win7-windows-msvc\release\jxc-server.exe。构建脚本内部设置 VS DevShell、link.exe 与 RUSTFLAGS=-C target-feature=+crt-static，目的是静态 CRT、避免目标机安装 VC++ Redistributable / UCRT。若构建失败，留存完整 stderr，先修工具链再重试；不要改用 x86_64-pc-windows-msvc 产物冒充 Win7 目标。

PE 导入表检查必须在拷贝前做：执行 .\scripts\check-win7-imports.ps1 -Binary .\target\x86_64-win7-windows-msvc\release\jxc-server.exe。脚本列出完整 dumpbin /imports，并对 GetSystemTimePreciseAsFileTime、WaitOnAddress、CreateFile2、GetLogicalProcessorInformationEx 等 Win8+ 常见 API 命中时以 exit 2 告警。命中不等于自动失败，需逐条人工核对目标系统最低版本与延迟加载路径并登记结论。静态 CRT 构建不应出现 VCRUNTIME140.dll 或 api-ms-win-crt-*.dll；若出现，说明没用上静态 CRT，回到构建配置修复，不要通过安装运行库放宽。脚本只是 triage，不是兼容性证明；完整导入表仍需人工过一遍，最终以实机为准。

打包与哈希：用 Get-FileHash 记录 SHA-256，建议使用独立干净目录，只放 exe 与必要 README，不放 .env、数据库或其它 DLL。把 exe 与 SHA-256 值一起交给 Win7 机。不要携带 .env：单 exe 默认 profile 在仅编译 sqlite,embedded-web 时为 windows-single，会读 exe 同目录的 jxc.db；携带 .env 可能把 profile 覆盖成 server 导致启动失败。

## 四、Win7 目标机准备与部署

新建独立目录，例如 C:\JXC-Win7\，只放 jxc-server.exe 及可选说明文本。确认同目录没有 jxc.db、.env 残留，模拟首次安装。记录系统信息：winver、systeminfo，确认 OS Name 为 Microsoft Windows 7 Service Pack 1、System Type 为 x64-based PC。记录已装补丁：wmic qfe list brief 或 systeminfo 过滤 KB。若 PE 检查或启动报错指向 KB2533623（GetSystemTimePreciseAsFileTime 等），先在隔离测试机安装该补丁再重试，并把需要补丁写进发布说明。

启动应用时保持默认环境变量，验证双击或命令行即启动的默认路径：进入目录后运行 jxc-server.exe。期望进程不退出，日志显示 SQLite + embedded-web，监听 127.0.0.1:3000（默认）。若一闪而过，先确认没有继承 JXC_PROFILE=server、DATABASE_URL、SQLITE_PATH 等环境变量。

新开命令行做健康探测：Invoke-WebRequest 访问 /health/ready 期望 200 且 status 为 ready，访问根路径期望 200 HTML，访问 /products 期望 200 HTML（SPA fallback），Test-Path 检查 C:\JXC-Win7\jxc.db 为 True。确认无额外运行时：在程序和功能里确认未装 PostgreSQL、Redis、WebView2、VC++ Redistributable；如确需某运行库，记作失败项并回到构建配置修复。

## 五、实机验收步骤

首次启动会自动引导管理员账号。按 deploy/windows/README.md 的流程首次登录后立即改密，并把初始凭据文件删除。每一步的 HTTP 状态与关键响应体存成截图或文本，命名 win7-step-N-*。

浏览器核心流程（NFR-8，需 R2）：打开 http://127.0.0.1:3000/ 用 Firefox ESR 115 或 Supermium 加载，登录页渲染、JS 与 WASM 均 200、浏览器控制台无未捕获异常；管理员登录进入应用壳；基础资料新建仓库 WIN7-WH 与商品 WIN7-P，创建成功且列表可搜索到；采购入库新建采购单，选 SKU、仓库、数量，提交、审核、执行后单据 closed，库存余额新增对应数量，/api/v2/stocks 有值；销售出库新建销售单，数量不超过入库量，提交、审核、执行后单据 closed，库存余额减少，/api/v2/stock-flows 出现出库流水且 quantity_after 不小于 0；库存查询页查看余额与台账，数值与入库出库一致；退出登录后回到登录页，刷新后需重新登录。

若浏览器因不支持 WASM / ES 特性失败，按 NFR-8 记录具体报错，尝试另一款 R2 浏览器；仍失败则 NFR-8 判不通过，须提供并验证兼容方案，不得以 API 都通过替代。

API 等价快速核对（可与浏览器流程并行）：用同一会话 Cookie 逐个请求并记录状态码与 data。登录 /api/auth/login，取 jxc_session Cookie；/api/auth/permissions 的 data.manage_master_data 为 true；/api/v2/stocks 按仓库 id 查询，含入库出库后余额；/api/v2/stock-flows?limit=50 含 purchase 与 sale 流水。

重启持久化（在 Win7 上复验）：正常结束进程（Ctrl+C 或关闭窗口，不用强制结束，否则无法观察优雅停机），重新执行 jxc-server.exe，用同一目录同一密码登录。查询仓库 WIN7-WH、商品 WIN7-P、库存余额与流水，应与重启前一致；浏览器重复库存查询能看到同样结果。记录 jxc.db 的 SHA-256，重启前后文件内容可能变化，重点是数据可读且一致。

## 六、验收证据清单

| 编号 | 证据 | 来源 | 通过标准 |
| --- | --- | --- | --- |
| E1 | 系统版本/架构/SP | winver、systeminfo 截图或文本 | 6.1.7601、Service Pack 1、x64 |
| E2 | 补丁列表 | wmic qfe list brief 输出 | 列出实际补丁，记录是否需 KB2533623 及结论 |
| E3 | 浏览器版本与授权说明 | 浏览器关于页截图 | 明确品牌版本，且在 R2 支持清单内 |
| E4 | 二进制 SHA-256 | Win7 机上 Get-FileHash jxc-server.exe -Algorithm SHA256 | 与构建侧哈希逐字符一致 |
| E5 | PE 导入表检查报告 | check-win7-imports.ps1 完整输出 + 人工核对结论 | 命中项逐条有结论，无未解释的 Win8+ API，无 VCRUNTIME / UCRT 依赖 |
| E6 | 启动与就绪 | 启动与健康探测输出截图，含 jxc.db 生成 | ready=200、首页与 SPA=200、数据库同目录生成 |
| E7 | 无额外运行时 | 程序和功能截图或文本 | 未装 PostgreSQL、Redis、WebView2、VC++ Redistributable；否则记失败 |
| E8 | 浏览器核心流程 | W1 至 W7 截图或录像与控制台 | 登录、入库、出库、查询、退出全通过，无 console error |
| E9 | API 等价核对 | 命令输出 | 权限、库存余额、流水返回符合预期 |
| E10 | 重启持久化 | 重启前后查询截图 | 仓库、商品、余额、流水一致，重新登录成功 |
| E11 | 应用日志 | exe 标准输出与错误输出重定向文件 | 无 panic 或未处理错误，记录关键请求 |
| E12 | 失败项与处置 | 失败升级表 | 每个失败项有原因与处置或转交结论 |

失败与升级路径：双击一闪而过时清除 JXC_PROFILE、DATABASE_URL、SQLITE_PATH 环境变量，确认默认 profile=windows-single；启动报缺 DLL 时检查是否用了静态 CRT 构建并查看 PE 检查是否含 VCRUNTIME / UCRT，修构建配置重编，不靠安装运行库通过；启动报 API 不存在时在隔离机验证 KB2533623 并写明前提，或换用不触发该 API 的依赖重编；浏览器白屏或 WASM 报错时换另一款浏览器并查 console 具体报错，仍失败则 NFR-8 判不通过；入库出库无库存变化时用 API 直接调用区分前后端问题，记录失败项交研发定位。

## 七、完成后的登记动作

全部证据齐备后，由负责人确认再执行：把验收报告第 16.4 节 Win7 项从 blocked 改为通过，填入 E1 至 E12 路径与结论，第 16.3 节 AC-17 状态从部分或 Win7 blocked 改为通过；把任务队列 Task 17 状态改为 completed 并登记 TR-17.2 证据；若发现需要 KB2533623 等补丁或限定浏览器，同步更新运维文档、Windows 部署说明与发布说明的前提条件章节；重新打包发布产物（哈希会变化），按真实发布流程重跑 PE 检查、哈希与干净目录冒烟。
