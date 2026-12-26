# 技术架构与工程约定 — RFM

> 本文档说明技术栈、模块结构、线程与通信模型、关键实现约定、崩溃与日志设计、依赖与许可、已验证的技术基线、版本锁定策略、开发/发布约定以及新增功能的流程。产品范围见 [`product.md`](product.md)，界面规格见 [`ui-spec.md`](ui-spec.md)，取舍原因见 [`design-notes.md`](design-notes.md)。

## 1. 技术栈

> 产品显示名为 **RFM**（Remote File Manager）；crate 名 `rfm`、数据目录与凭据服务名 `RemoteFileManager` 等内部标识保持不变。

**Rust + GPUI 0.3.x + GPUI Kit 1.x**，SFTP 用 `russh` + `russh-sftp`，原生 Windows 桌面应用，零 WebView / 零 .NET 运行时。

- **GPUI**（Apache-2.0）：Zed 开源的 GPU 加速 GUI 框架。Windows 下使用 **Win32 窗口 + DirectX 11 渲染 + DirectWrite 文本**。
- **GPUI Kit**（Apache-2.0，原 `gpui-component`，Longbridge 维护）：构建在 GPUI 之上的组件库与应用框架，提供虚拟滚动数据表格、表单、对话框、上下文菜单等组件；可选的 `gpui-wry` WebView 模块**不启用**。
- **SSH/SFTP**：`russh` + `russh-sftp`（纯 Rust，支持 ed25519/OpenSSH 密钥），异步运行于 `tokio`。
- **系统集成**：`rfd`（原生文件/文件夹对话框）、`keyring`（Windows 凭据管理器）、GPUI 原生 OLE 拖入（无需 `windows` crate）；`windows` crate 仅在 P1 需要 OLE 拖出时按需引入。
- **分发**：单个 `RFM.exe`，`+crt-static` 静态 CRT，无附属 DLL、不要求安装 VC++ 运行库。

### 为什么选它

| 方案 | 轻 | 低延迟 | 稳定/成熟 | 许可 | 结论 |
|---|---|---|---|---|---|
| **Rust + GPUI + GPUI Kit** | 单 exe 无运行时，实测 ~24.5 MiB、常驻内存 58–62 MB | GPU 渲染 + DirectWrite，原生进程 | 底层有 Zed 验证；组件层较新 | Apache-2.0 | **选定** |
| WPF + .NET 10 + SSH.NET | 自包含 ~65 MB 或需运行时 | 原生，快 | 非常成熟 | MIT | 备选（未启用） |
| Tauri 2 + WebView2 | 依赖系统 WebView2，内存偏高 | 中 | 成熟 | MIT/Apache | 排除（WebView） |
| Qt 6 + libssh2 | 内存较低 | 好 | 成熟 | LGPL/商业 | 排除（成本/许可） |
| Electron | 重（150–300 MB 内存） | 一般 | 成熟 | MIT | 排除（不符合轻） |
| egui | 轻 | 快 | 社区较成熟 | MIT/Apache | 次备选（UI 精细度不足） |
| WinUI 3 | 偏重（Windows App SDK） | 中 | 中 | MIT | 排除 |

关键取舍：选 GPUI 换取更小的分发体积、零运行时依赖与更好的性能上限；选 GPUI Kit 获得虚拟滚动大表格、右键菜单、对话框、输入组件与设计系统，省掉大量自绘控件工作。

## 2. 架构与模块

保持**单个 crate**（不拆 workspace），顶层模块按职责划分；核心逻辑不依赖 UI，UI 不直接操作 russh/tokio 细节。

```mermaid
flowchart TB
    UI["UI 线程（GPUI 主线程）<br/>多标签视图 / 输入 / 状态折叠 / 25 ms 轮询所有标签"]

    subgraph CORE["应用与后台服务"]
        CONN["ssh/ 连接管理器<br/>每标签一个 SshService 实例<br/>认证 / known_hosts / KeepAlive / 重连"]
        FS["sftp/ 目录与文件操作<br/>命令 + request_id 事件"]
        XFER["transfer/ 传输引擎<br/>每标签串行队列 / 续传 / 冲突 / 速度聚合"]
        CFG["config/ + credentials<br/>profiles.json / settings.json / 凭据管理器"]
        LOG["logging/ + 崩溃兜底<br/>app.log / panic hook"]
    end

    GUARD["看守进程 RFM.exe --crash-guard &lt;pid&gt;<br/>主进程异常退出时显示错误页"]

    UI -->|"Command（非阻塞 send）"| CONN
    UI -->|"Command"| FS
    UI -->|"Command"| XFER
    UI -->|"小文件同步读写（原子写入）"| CFG
    CONN -->|"Event"| UI
    FS -->|"Event"| UI
    XFER -->|"Event"| UI
    FS -->|"控制连接上的 SFTP 通道"| CONN
    XFER -->|"同连接额外 SFTP 通道（RawSftpSession）"| CONN
    CONN -.->|"日志"| LOG
    FS -.-> LOG
    XFER -.-> LOG
    CONN -.->|"崩溃信息"| GUARD
```

| 模块 | 状态 | 职责 |
|---|---|---|
| `ui/` | 已有（含多标签、远程浏览与文件操作） | GPUI 视图、交互状态、输入映射；不直接碰 russh/tokio |
| `app.rs` | 已有 | 组装 `AppServices`、多标签外壳与每标签 slot、事件分发与折叠、根渲染；保持"薄" |
| `ssh/` | 已有 | 物理连接生命周期、认证、known_hosts、KeepAlive、自动重连（首试立即 + 0.5→1→2→5→10 s 封顶，`RetryNow` / `Disconnect`、终止类错误分类、凭证内存复用）、Windows 电源恢复通知与 SFTP 3 s 唤醒探测（`power.rs`）；只管连接 |
| `sftp/` | 已有 | 基于控制连接的目录列举、元数据、新建/重命名/删除；命令 + 事件 |
| `transfer/` | 已有 | 每标签独立 `TransferService`（每标签串行文件任务、独立 SFTP 通道 `RawSftpSession`、`.rfmpart` 续传、冲突确认、重试、等待重连、速度/进度聚合）；`pipeline.rs` 上传下载、`service.rs` 队列与事件、`error.rs`/`model.rs`/`speed.rs` 纯逻辑 |
| `config/` | 已有 | `profiles.json`、`settings.json` 原子读写、只读启动预检 `inspect`（不修改文件）与损坏检测；持久化列宽/排序/隐藏文件/上次下载目录/共享底部抽屉/`remember_window_geometry`/窗口几何 `window`/上次连接 `last_profile_id` |
| `credentials.rs` | 已有 | Windows 凭据管理器 + 内存实现 |
| `logging.rs` | 已有 | 分级日志、内存环形缓冲、2 MiB × 3 份轮转、全局 panic 钩子（写 `[ERROR] [panic]` 与 `crash.json` 后退出 101）、崩溃元数据读写与陈旧清理（见 §6） |
| `platform/`（或 `ui/` 内薄封装） | 新增 | rfd 对话框、拖入路径、剪贴板、资源管理器打开日志/定位文件 |
| `crash_guard.rs` | 新增 | 同一 exe 的隐藏看守模式解析/启动、Win32 进程等待（`OpenProcess` / `WaitForSingleObject` / `GetExitCodeProcess`）、崩溃报告构造、日志目录打开与重新启动（见 §5） |

**不做**：多 crate workspace、插件系统、通用事件总线、多窗口/标签拖出/分屏；单窗口内支持多标签（每标签独立会话），以后需要扩展（编辑、本地视图、独立传输连接）时在现有模块边界上增加，不提前搭架子。

### 当前代码布局

| 路径 | 说明 |
|---|---|
| `Cargo.toml` / `Cargo.lock` | crate `rfm` 0.1.0（edition 2024，bin `RFM`）；锁定全部依赖 |
| `rust-toolchain.toml` | Rust 1.100.1（rustfmt、clippy） |
| `.cargo/config.toml` | `x86_64-pc-windows-msvc` 启用 `+crt-static` |
| `themes/rfm-light.json` | RFM Light 主题与设计 token |
| `src/main.rs` | 入口、CLI 参数（`--version`、`--help`、`--exit-after-ms`、`--data-dir`、`--memory-credentials`、`--automation-scenario`、内部看守模式 `--crash-guard`） |
| `src/app.rs` | 主窗口外壳（全局状态、标签列表、激活标签 slot 与事件处理） |
| `src/theme.rs` | 主题预置与字体探测（避免启动时字体枚举开销） |
| `src/launch.rs` | 数据目录解析、自动化场景启动 |
| `src/assets.rs`、`src/icons/` | 内嵌图标资源与双色工具栏 SVG 模板（`{main}`/`{accent}` 占位；GPUI svg 单色渲染，按主笔画/强调拆成两层叠加）；图标取自 Tabler Icons（MIT）与 Bootstrap Icons（MIT），来源与许可见 `src/icons/README.md` |
| `src/logging.rs` | 日志（`%LOCALAPPDATA%\RemoteFileManager\logs\app.log`；轮转、panic 记录、`crash.json`） |
| `src/crash_guard.rs` | 看守进程等待/报告/启动与崩溃页动作（`--crash-guard <pid>`） |
| `src/config/` | `paths.rs`、`profile.rs`、`store.rs`、`settings.rs`：`profiles.json` 与 `settings.json` 读写 |
| `src/credentials.rs` | keyring 凭据存储 + 内存测试实现 |
| `src/ssh/` | `service.rs`（连接引擎/运行时/通道/自动重连）、`power.rs`（Windows 电源恢复通知）、`known_hosts.rs`、`auth.rs`、`test_server.rs`、`engine_tests.rs` |
| `src/ui/` | `state.rs`、`palette.rs`、`widgets.rs`、`tabs.rs`（标签状态槽、标签顺序逻辑、40 px 标题/标签栏与快捷键）、`home.rs`（上次连接高亮）、`connect_dialog.rs`、`hostkey.rs`、`remote.rs`（远程视图、重连横幅/遮罩与交互）、`files.rs`（远程浏览纯状态与格式化）、`log_console.rs`（单行全局状态栏、共享底部抽屉两页与日志筛选/复制）、`overlays.rs`（右键菜单、删除确认、断开确认）、`settings.rs`（设置标签页 `Screen::Settings` 左侧分类导航与右侧分类页面、开关组件、文件夹打开动作）、`tabs.rs`（标题栏齿轮按钮打开/聚焦设置标签页）、`recovery.rs`（独立启动恢复窗口）、`crash.rs`（全窗口错误页） |
| `scripts/check-exe.ps1` | Release 独立 exe 门禁（非系统导入 = 0、同目录 DLL = 0） |
| `scripts/e2e-m1b.ps1` | 连接闭环端到端自动化脚本（截图输出到 `docs/screenshots/`，已被忽略） |
| `.github/workflows/ci.yml` | CI：fmt / clippy / test / release / 独立 exe 门禁 / `cargo audit` |

## 3. 线程与通信模型

### 3.1 线程模型

| 线程 / 进程 | 职责 | 约束 |
|---|---|---|
| **UI 线程**（GPUI 主线程） | 渲染、输入、把事件折叠进各标签 UI 状态；小文件配置读写（毫秒级原子写） | 不做网络/长阻塞 I/O；不直接调用 russh/tokio API |
| **`rfm-ssh` 运行时**（单后台线程 tokio，进程内共享，已有） | 各标签的物理 SSH 连接（每标签一个 `SshService` worker，各自的 `active_sftp` 与会话）、认证、known_hosts、KeepAlive；`sftp/` 每标签一个 `FsService` worker 的目录与文件操作任务；`transfer/` 每标签一个 `TransferService` worker 的传输调度、`RawSftpSession` pipeline、进度/速度聚合（不新建线程或运行时） | 通过各自命令/事件通道与 UI 通信 |
| **短阻塞任务** | 私钥解密（`spawn_blocking`）、rfd 原生对话框（独立后台线程 + channel） | 绝不在 UI 线程或异步 worker 上执行 |
| **看守进程** | `RFM.exe --crash-guard <pid>`，普通运行时只等待主进程，不加载界面 | 正常退出时随主进程结束，不留孤儿 |

### 3.2 连接模型（单窗口多标签，每标签独立会话）

- **逻辑会话**与**物理连接**分开：每个标签是一个逻辑会话，拥有独立的 `SshService` + `FsService`、独立的 `ConnectionUi` 与 `RemoteBrowser` / `RemoteUi`。
- **连接归属**：每个标签最多同时保持一个活动会话（一条物理连接 `Control`）；不同标签的连接彼此独立，可同时在线并连接相同或不同的主机。标签内的新连接会替换该标签旧会话，但远程标签胶囊菜单「新建连接…」始终在新标签中打开，不替换当前会话。
- **工作单元**：`AppShell` 持有 `tabs: Vec<TabEntry>` 与 `active_tab: TabId`；激活标签的完整状态槽内联在 `AppShell::active`（`TabSlot`），非激活标签的槽存放在各自 `TabEntry.slot`。切换标签时交换两个槽（`std::mem::swap`），现有 `self.active.*` 处理逻辑无需按标签重写；关闭标签断开并丢弃该槽的 SSH/SFTP 服务与输入实体。
- **共享资源**：各标签共享进程内 `rfm-ssh` 运行时、`AppLog`/日志桥、配置存储、`known_hosts` 文件（写入由进程级互斥串行化）与 `settings.json`；排序、隐藏文件开关、列宽按全局设置持久化。
- **传输**：每个标签的 `TransferService` 在 `Event::Connected` 后通过本标签 `SshService::open_transfer_sftp` 在同一已认证 SSH 连接上额外打开一条 SFTP 通道（`channel_open_session` + `request_subsystem("sftp")`，不重新认证/不新建 TCP），包装为 `RawSftpSession`，与控制浏览的 `SftpSession` 隔离；不依赖"全局唯一活动连接"。连接断开时通道随连接关闭，传输错误归类 `ConnectionLost` 并进入等待重连；同配置重连后再申请通道并按 `.rfmpart` 偏移续传，不同配置替换则旧任务失败。
- **约束**：`sftp/`、`transfer/` 不得依赖"全局唯一活动连接"，只持有连接/通道句柄；连接关闭后，其上未完成的请求统一以"连接已断开"失败。

### 3.3 通信约定

- **方向**：命令入（UI → 后台，非阻塞 `send`），事件出（后台 → UI，`try_recv_event`）；UI 的 25 ms 定时器遍历**所有标签** drain 各自的 `ssh` / `sftp` 事件并折叠进对应槽。后台标签处理事件时禁止抢占焦点（`AppShell::background_poll` 抑制 `focus_root`），其待处理焦点标志与主机指纹提示保留到该标签被激活时再消费。按子系统划分 `Command`/`Event`（`ssh`、`sftp`、`transfer`），不引入全局事件总线。
- **请求-响应**：请求带 `request_id: u64`（`FsCommand::{Attach, Detach, ListDir, CreateFolder, CreateFile, Rename, Delete}` ↔ `FsEvent::{Listed, ListFailed, FolderCreated, FolderCreateFailed, FileCreated, FileCreateFailed, Renamed, RenameFailed, DeleteItem, DeleteFinished}`）；UI 按 `request_id` 丢弃过期结果，解决快速连续导航的竞态。
- **用户决策流程**：后台发带 `id` 的 `Prompt` 事件，UI 发带同一 `id` 的回复命令（主机指纹；传输同名冲突由 `TransferService` 在快照中暴露 `pending_conflict`，UI 发 `ResolveConflict { root_id, item_id, choice, apply_to_all }`）；取消/超时语义随事件定义。
- **进度**：传输进度变化在 worker 内合并，快照节流至约 10 次/秒（100 ms）；速度约 0.5 s 采样（~1 s 滑窗），状态栏总速度由快照中 Running 根任务速度求和。
- **错误模型**：统一为"稳定分类 `kind()` + 阶段 `stage()` + 中文 `user_message()`"（现有 `ConnectError` 模式推广到 Fs/Transfer 错误）；日志记录分类与安全上下文，不记录凭据。
- **取消**：按 request/task id 发送取消命令（取消令牌）；传输取消靠 1 MiB 在途上限保证 ≤500 ms 生效。

## 4. 关键实现约定

这些是踩过坑或反直觉、改动时容易踩中的约定（代码注释中的同名说明与此一致）：

### 4.1 原生对话框与拖入
- `rfd 0.18.0` 必须在**后台线程**调用阻塞的 `pick_*`（主线程先 `set_parent(window)`），经 channel/后台任务取回主线程刷新。**禁止在 GPUI 回调内同步调用**（实测 abort），也禁止主线程 `recv()` 阻塞等待（界面卡死）。
- 资源管理器拖入使用 GPUI 0.3.0 Windows 原生 OLE `IDropTarget`/`CF_HDROP` → `ExternalPaths` + `on_drag_move`/`on_drop`/`on_file_drop_exit`，无需 `windows` crate；只接受真实文件/文件夹（虚拟文件忽略）；升级 GPUI 需回归拖入。

### 4.2 SSH / SFTP
- 依赖特性：`russh = "=0.67.1"` 需 `default-features = false, features = ["ring","flate2","key-rsa","key-ecdsa","key-encryption"]`（仅 `ring` + `flate2` 不支持 RSA/ECDSA/带口令私钥）；RSA 签名由 `rsa 0.10.0` 完成（RUSTSEC-2023-0071 已修复，`cargo audit` 0 漏洞）；不启用 `aws-lc-rs`。
- 主机密钥：使用 `russh::keys::known_hosts::{check_known_hosts_path, learn_known_hosts_path}` + `SHA256:` 指纹；应用自管 known_hosts，未知时仅"信任并保存"继续（TOFU）、指纹变化必拒且不覆盖原记录、仅"更新指纹并继续"二次确认后继续；不读写用户 `~/.ssh/known_hosts`。
- 公钥认证：RSA 哈希用 `best_supported_rsa_hash()` 依服务端 `server-sig-algs` 选择；私钥用 `load_secret_key`，区分 `passphrase_required` / `wrong_passphrase`；带口令私钥解密放阻塞线程（`spawn_blocking`），绝不在 UI 或异步 worker 线程执行。
- SFTP 会话：`channel.request_subsystem(true, "sftp")` + `into_stream()` 建 `russh-sftp` `SftpSession`；连接后用 `canonicalize(".")`（SFTP `realpath(".")`）得到主目录。
- 传输通道：`SshService::open_transfer_sftp(timeout)` 向 worker 发送一次性请求，worker 在活动会话上 `channel_open_session` + `request_subsystem(true, "sftp")`（默认 10 s 超时）并返回 `Arc<RawSftpSession>`（`init().await`，请求超时 10 s）；打开/失败分别记录 `transfer_channel_opened` / `transfer_channel_failed kind=<not_connected|timeout|transport>`。
- 连接参数默认：`client::Config` 中 `keepalive_interval = 10 s`、`keepalive_max = 2`（禁用为 0）、`inactivity_timeout = None`、`nodelay = true`；静默黑洞发现 ≈ `(max + 1) × interval` ≈ 30 s；`russh-sftp` 单请求 10 s 超时视为连接异常信号。
- 重连状态机：退避 `[0.5, 1, 2, 5, 10]` 秒封顶 10 s；状态 `Disconnected / Connecting / Reconnecting{Waiting, Attempting} / Connected`；快照含 `failures`、`next_retry_at`、`last_disconnect_kind`（`Remote{reason,message}` / `KeepaliveTimeout` / `Error`）；命令 `connect / retry_now / disconnect / set_current_dir`；不并发、不重叠重连。
- 连接引擎：进程级共享 tokio 运行时（`rfm-ssh`）+ 每标签独立的 `SshService` 命令/事件通道；事件 `StateChanged / HostKeyPrompt / Connected / ConnectFailed / Disconnected` 顺序有保证；等待指纹决策期间暂停连接超时；任何决定前不发送认证凭据；`ConnectError` 稳定分类并给出中文提示；每个标签同一时间最多一个活动会话，同标签内发起新连接先断开旧会话；自动重连/退避由 `ssh/power.rs` 与 `ssh/service.rs` 提供（见 §5/§6）。

### 4.3 传输引擎

- **归属与并发**：每标签独立 `TransferService`（worker task，复用 `rfm-ssh` 运行时）；**每标签串行**：同一标签同一时间最多 1 个文件任务处于传输/冲突确认中，根任务按入队 FIFO 顺序逐个处理；跨标签互不限制。标签关闭/窗口关闭向服务发送关闭语义（`Drop` 发送 Shutdown），取消进行中 pipeline 并退出 worker。
- **通道**：使用 `SshService::open_transfer_sftp` 申请的独立 `RawSftpSession`（见 §4.2）；不经过 `FsService` 队列，传输不阻塞目录浏览；连接断开/不同配置重连时等待中任务失败或保留。
- **pipeline**（`transfer/pipeline.rs`）：上行有序 `write_nowait` 窗口；下行并发读请求 + 按连续前缀重排写入本地临时文件。分块 128 KiB、并发 8、在途字节上限 1 MiB、请求超时 10 s、取消 close 预算 250 ms；下载先 `seek(offset)` 再按偏移写，上传按显式偏移写。`SftpSession::File` 会丢失 `StatusCode`，不用于传输。
- **临时文件与续传**：目标同目录 `<名称>.rfmpart`；续传偏移 = 临时文件大小；开始/续传前校验源 `size`/`mtime`：变化或临时文件大于源 → 丢弃临时文件整文件重传并提示「源文件已变化，已重新传输」；完成后关闭句柄 → 上传优先 `posix_rename` 原子覆盖（服务端不支持则删除目标后 `rename`，目标为目录则递归删除），下载关闭本地文件后必要时删除目标再 `rename`；重命名成功才视为 Done。
- **冲突（US-408）**：文件项写入前检查目标是否存在 → 返回 `Conflict` 并阻塞本标签下一项，快照暴露 `ConflictPrompt`；`Overwrite`/`Rename` 重新执行该项，`Skip` 清理临时文件并计入跳过，`Cancel` 取消当前项及同批次未开始项；「全部应用」策略记录在本标签同一批入队（`batch_id`）的根任务上，后续同批次冲突自动应用，批次结束清除；自动重命名 `名称 (1).扩展名`（无扩展名 `名称 (1)`）递增检查不冲突。
- **错误与重试**：`TransferError { kind, stage, detail }` 分类 `Permanent`（直接失败）/ `Transient`（自动重试 2 次，间隔 1 s、3 s，从当前偏移续传；仍失败转 Failed）/ `ConnectionLost`（立即转 WaitingReconnect，并标记同标签其余未完成任务等待重连）；手动重试保持 `.rfmpart` 偏移与已选策略。
- **速度与快照**：`SpeedMeter` ~0.5 s 采样、~1 s 滑窗；文件夹根速度 = 当前运行子项速度（每标签串行故为单子项）；总速度 = 所有 Running 根速度之和；ETA = 剩余字节 / 速度（向上取整，>99 小时显示上限）；worker 以 100 ms 节流发送 `TransferSnapshot { tasks, pending_conflict, channel_ready }`；完成上传后发 `UploadCompleted { remote_dir }`，`poll_engine` 在当前目录匹配时刷新远程列表。
- **日志原始事件**：`transfer_queued / started / child_started(DEBUG) / finished / failed / retry / resumed / source_changed / conflict / cancelled / waiting_reconnect / removed / channel_opened / channel_failed / drop`，字段见 `docs/ui-spec.md` §2.12 与 `logging` 约定；不记录每块进度、文件内容或凭据。
- **递归**：文件夹枚举（`scan_upload` / `scan_download`）按名称排序；不跟随符号链接/目录联接（遇到跳过并计入 `skipped`）；显式选择的单个根符号链接按目标处理；空目录也会创建。下载扫描（`scan_download_with_progress`）以最多 8 个并发目录列举（`JoinSet`，同一额外 SFTP 通道）避免高延迟链路逐目录串行等待，并节流上报 `ScanProgress { root_id, items, bytes }` 到 worker，更新准备中任务的总字节与已发现项数（`TransferTask::scan_items`），界面副行实时显示「已发现 N 项 · 大小」；`readdir` 遇到 `SSH_FX_EOF` 或空 `Name` 包即结束目录，避免异常服务器导致死循环；最终文件列表按相对路径排序。
### 4.4 配置与凭据存储
- `%APPDATA%\RemoteFileManager\profiles.json`：`{"version":1,"profiles":[...]}`；version 不匹配视为不可用；不含密码/口令/私钥内容；写入为同目录 `.tmp` + rename 原子替换；复制配置不复制已保存凭据；删除配置同步删除凭据。
- `settings.json`：`{"version":1,"show_hidden":true,"sort":{"column":"name|size|modified|permission","ascending":true},"column_widths":{"name":400,"size":92,"modified":136,"permission":108,"kind":88},"last_download_dir":null,"bottom_drawer_height":280.0,"bottom_drawer_page":"transfer","remember_window_geometry":true,"window":null,"last_profile_id":null}`；与 profiles 相同的原子写入、版本校验与损坏备份（`.bak`，已存在则追加时间戳）逻辑。列宽读取时钳制在 48–1200 px；抽屉高度默认 280、读取/写入钳制 140–1200、实际使用再按窗口高度动态限制，非法页签回退 `transfer`；`window`（`x`/`y`/`width`/`height`/`maximized`）尺寸须在 720×480 ~ 10000×10000 且启动时至少与一个显示器可见区域重叠 160×80 px，否则回退居中 1120×720；变化经 `observe_window_bounds` 去抖约 400 ms 写入，关闭前补写；`last_profile_id` 在连接成功时写入，仅首页高亮不自动连接；`remember_window_geometry` 默认 `true`，为 `false` 时启动忽略并清除 `window`、不恢复几何（居中 1120×720），窗口移动/缩放不再写入且关闭前不补写；旧文件缺省字段使用默认值。排序、隐藏文件、列宽、上次下载目录、抽屉页签/拖拽释放高度在交互后立即写入（拖拽中只改内存）；抽屉开合状态不持久化，每次启动默认收起（旧文件中的 `bottom_drawer_open` 字段被忽略）。
- 配置损坏/不可读时不覆盖原文件：启动先做只读 `inspect` 预检，`profiles.json` / `settings.json` 异常时显示启动恢复窗口，只有用户选择"备份并重建"才对损坏文件改名为 `.bak` 并以默认配置继续（健康文件保留），选择"退出程序"不改动文件（见 §5）。
- Windows 凭据管理器服务名 `RemoteFileManager`，账号 `<profile-id>:password` / `<profile-id>:passphrase`；选择"记住"且留空表示保持已保存，不勾选"记住"则删除已保存凭据；Windows 上 `keyring` 仅编译 `keyring-core` + `windows-native-keyring-store`。

### 4.5 首页"连接"规则
- 密码认证：有已保存密码 → 直接连接；否则打开预填连接对话框。
- 私钥认证：有已保存口令 → 直接连接；无已保存口令 → 直接以无口令尝试（不弹框）；仅当失败原因为"需要口令 / 口令错误 / 已保存凭据缺失"时，自动打开预填连接对话框并在表单错误区显示原因（口令框聚焦）。
- 其余错误：首页来源 → Toast，对话框来源 → 对话框内错误。

### 4.6 远程浏览与文件操作
- **状态与渲染分离**：`ui/files.rs` 的 `RemoteBrowser` 是纯状态（路径与历史、条目、可见行、选区、过滤、排序、行内编辑、删除批次），不依赖 GPUI，可单测；`ui/remote.rs` 负责命令发送、事件折叠与渲染。列表用 `uniform_list` 虚拟滚动（行高 28 px）。
- **路径跳转先验证再切换**：路径栏输入绝对路径或 `~` 后，先以 probe 请求列举目标目录；成功才切换当前目录、压入历史并清空过滤；失败只显示路径输入框红框与 Toast，停留在原目录与原列表。
- **防竞态**：每次列举带新的 `request_id`；`RemoteBrowser` 只接受当前挂起请求的响应，其余丢弃。
- **可见行与选区**：条目按"文件夹（含指向目录的符号链接）优先 → 排序列方向（名称升/降序，其余列升/降序）→ 同值按名称升序"排序；隐藏文件与过滤只影响可见行；选区限定为可见条目，过滤/刷新/删除后自动剔除不可见项。
- **列宽拖拽**：表头每个列表头右侧有 6 px 拖拽柄（位于单元格内右侧，热区不越出单元格）；释放时若宽度变化则立即写入 `settings.json`。
- **新建文件夹**：`CreateFolder` 在服务端从 `新建文件夹` 起尝试，若已存在则依次尝试 `新建文件夹 (2)`、`(3)`…（OpenSSH 对已存在目录返回通用 `FAILURE`，服务端重新 `stat` 确认冲突后换名）；成功后 UI 插入占位行（大小/时间/权限未知，待刷新补齐）并立即进入行内命名；Esc 仅退出命名并保留已创建的文件夹，改名确认走 `Rename`。
- **新建文件**：`CreateFile` 在服务端从 `新建文件` 起尝试，若已存在（文件或目录）则依次尝试 `新建文件 (2)`、`(3)`…；创建前先 `try_exists` 并额外使用 `CREATE | EXCLUDE | WRITE` 打开（不截断既有文件、不与并发创建竞争），关闭句柄即 0 字节文件；成功后 UI 插入占位行（类型 文件、大小 0 B，时间/权限待刷新补齐）并立即进入行内命名；Esc 仅退出命名并保留已创建的空文件，改名确认走 `Rename`。工具栏「新建 ▾」下拉与列表空白处右键均可触发。
- **重命名**：行内编辑；校验名称（非空、不含 `/`、不为 `.`/`..`）；服务端在 `rename` 前检查目标是否存在并返回 `AlreadyExists`；成功后原地更新行、选区与锚点；失败原因显示在行内输入框下方，Esc 取消恢复原名。
- **删除**：确认框列出条目；确认后为每一项发独立 `Delete` 请求并以 `DeleteItem` 逐项回报：成功立即从列表与选区移除并计数，失败项保留在列表中并记录原因，`DeleteFinished` 汇总后以一条错误 Toast 列出失败项与原因（部分失败不阻塞成功项）。删除期间对应行显示进行态。
- **原生对话框**：上传文件/文件夹、下载目录选择均通过后台线程 `rfd`（主线程 `set_parent`）完成，结果经 channel 回 UI；期间工具栏操作禁用，结果绑定发起标签（切换标签后旧结果被忽略并清理其 pending 标志）；上传以当前远程目录为目标入队并展开共享抽屉的传输页；下载目录写入 `last_download_dir`，对选中项逐个入队；「下载到「下载」文件夹」直接使用 `USERPROFILE\Downloads`。

### 4.7 多标签与界面状态隔离

- **每标签状态**：`TabSlot` 持有 `SshService`、`FsService`、`TransferService`、`ConnectionUi`、`RemoteBrowser`、`RemoteUi`（过滤/路径/行内输入及订阅、滚动位置、加载指示）、传输快照与 `TransferUi`（展开的根任务、冲突「全部应用」勾选、拖放高亮）以及该标签的右键菜单、连接删除确认、远程删除确认、连接对话框与其订阅、主机指纹焦点、待打开的预填连接对话框。切换标签不丢失各标签的传输任务与冲突对话框（冲突状态在 worker 快照中保留，后台任务继续运行）。
- **全局状态**：`ProfileStore`、`SettingsStore`、`AppLog`、共享底部抽屉 `LogConsoleState`（开合、高度、当前页签 传输/日志、日志列表、滚动与拖拽状态、滑动开关动画起点，开合仅会话内、每次启动默认收起，持久化高度/页签到 settings；模块筛选、仅错误/警告与筛选菜单开合为会话内 UI 状态）、`ToastQueue`、根焦点、活动标签列表与 `SshServiceConfig` 模板。状态栏/抽屉的日志与传输按钮通过纯函数 `visible_log_indices()` 过滤日志可见索引；`筛选日志` 下拉菜单位于根 overlay 层，Esc/点击外部/切页/收起/切标签/打开其他菜单时关闭；滑动开关用 GPUI `with_animation`（180 ms ease-out）在页面切换时平移白色滑块，从收起展开时静态定位。
- **输入订阅路由**：过滤/路径/行内输入订阅在创建时绑定所属 `TabId`，回调仅在 `AppShell::active.id == tab_id` 时执行，避免后台标签的编程式 `set_value` 或残留事件落到当前标签；对话框与原生私钥选择器结果同样绑定发起标签，切换后忽略旧结果。
- **切换清理**：切换前关闭当前标签的菜单、删除确认、连接对话框（不取消其在途连接）并取消行内/路径编辑，随后交换槽并把焦点交还根节点；目标标签的待聚焦标志（如主机指纹模态框）在其渲染时消费。
- **新建标签**：`+` / `Ctrl+T` 由 `new_tab_following_active` 处理：先记录激活标签的已连接会话所属 `profile_id`，创建并激活新标签后按首页「连接」同一流程重新连接（有已保存凭据直连；缺少已保存密码时打开预填连接对话框）；连接成功后 `begin_remote_session` 以 `session.home_dir` 打开该服务的用户主目录。激活标签为首页或连接中时，`followed_profile` 返回 `None`，新标签为普通首页标签；胶囊「新建连接…」与自动化场景仍调用 `new_tab` 创建空白首页标签。
- **关闭/退出**：关闭标签先发送断开并丢弃服务（worker 随通道关闭退出）；关闭最后一个标签关闭窗口；`AppShell::drop` 与退出计时器对全部标签发送尽力断开。
- **自动化**：`--automation-scenario tabs` 生成「首页 + linux-lab 已连接（激活）+ prod-web 连接中」三个标签；`transfer-panel` 在已连接远程视图上展开共享抽屉的传输页并注入确定性 demo 任务；`transfer-conflict` 注入同名冲突对话框；`log-console` 回归共享抽屉日志页（含筛选/仅错误/复制/「日志 ∨」收起入口）；`new-menu` 在已连接远程视图（选中 2 项）展开工具栏「新建 ▾」下拉菜单。

## 5. 崩溃恢复与启动恢复

### 5.1 运行时崩溃（画板 14）
- **Rust panic**：生产进程在 `AppServices::open` 后安装一次全局 `std::panic::set_hook`（`#[cfg(not(test))]`，看守进程不安装）。钩子带重入保护（再次进入直接退出 101）并在 `catch_unwind` 内执行：
  - 用非阻塞 `try_lock` 尽力写入 `[ERROR] [panic] event=panic kind=unexpected_error location=<file:line:col> thread=<name> message=<文本> backtrace=<单行>`（日志锁被占用时跳过文件写入，避免自锁）；
  - 原子写 `logs/crash.json`（`version`、`parent_pid`、`kind: "panic"`、`occurred_at` unix 秒、`log_path`；不含凭据或配置内容）；
  - 调用 `std::process::exit(101)` 结束主进程。不做进程内 GPUI 切页（避免 unwind 穿过 GPUI 的不确定性），统一由看守进程显示错误页。
- **看守进程**：主进程在 `AppServices::open` 成功后、打开主窗口前拉起 `RFM.exe --crash-guard <pid> [原始参数...]`（`CREATE_NO_WINDOW`，stdio 置空；启动失败只写 `crash_guard_spawn_failed` 警告日志，不影响主流程）。看守进程解析 `--crash-guard` 后先用 `kernel32` 原始 FFI 等待目标进程退出（不加载 GPUI）：`OpenProcess` 失败或退出码为 0（正常关闭、`--exit-after-ms`、退出程序）时静默退出；非 0 退出码时进入错误页：
  - 读取与 `pid` 匹配且 `kind = "panic"` 的 `crash.json` → 错误类型 `意外错误（UNEXPECTED_ERROR）`、发生时间来自元数据；
  - 否则（硬崩溃、无匹配元数据）→ `进程异常退出（退出码 0x…）`、发生时间为当前时间；
  - 读取后删除元数据；随后加载 GPUI 显示 1120×720 错误页（`ui/crash.rs`）。`--exit-after-ms` 同时用于错误页自动退出，便于自动化测试与截图。
- **错误页动作**：「打开日志文件夹」用资源管理器打开日志目录；「复制错误信息」复制错误类型/发生时间/日志路径并 Toast「已复制错误信息」；「退出程序」退出看守进程；「重新启动」以原始参数（去掉 `--crash-guard <pid>`）启动新主进程后看守退出，启动失败显示错误 Toast。
- **约束**：不留下孤儿看守进程（正常退出/自动化/`--exit-after-ms` 均回归检查）；看守自身不安装 panic 钩子、不再拉起看守；错误页/崩溃元数据不含凭据；关闭错误页等同退出看守。`--automation-scenario crash-error` 在主窗口内渲染同一 `CrashView` 用于截图回归（不实际崩溃）。
- 启动时 `AppServices::open` 清理与当前进程不匹配、损坏或陈旧的 `logs/crash.json`，避免误报上一次崩溃。

### 5.2 启动恢复（画板 15 / 15b）
- 启动流程：解析参数与数据路径 → 只读预检 `profiles.json` 与 `settings.json`（`ProfileStore::inspect` / `SettingsStore::inspect`：区分不存在、可读、损坏/不可读/版本不支持，返回原路径与备份路径预览；**不备份、不改名、不覆盖**）。无问题时按原流程打开服务与主窗口。
- 有问题时先打开独立恢复窗口（`ui/recovery.rs`，560×352；两个文件同时损坏时高度 416 并在同一卡片列出两组路径；无原生关闭按钮/不可缩放、无 Esc 关闭）：「备份并重建」调用 `AppServices::open`（仅对损坏文件按现有规则改名为 `<名称>.bak`，已存在则追加时间戳；健康文件保留原样），写 `config_recovered` 日志（`file` / `backup`），关闭恢复窗口并打开主窗口（应用几何、不再弹旧 toast）；「退出程序」或关闭恢复窗口直接退出，不改动任何文件。
- 恢复窗口不可缩放；启动失败时在按钮左侧显示错误信息。自动化场景 `startup-recovery` 使用演示路径（`%APPDATA%\RemoteFileManager\profiles.json`）展示同一窗口，不触碰真实文件。

## 6. 日志

保留自研 `AppLog`（不引入 `tracing` 整套依赖），目标是收到用户反馈的 `app.log` 就能定位问题：

- **位置**：`%LOCALAPPDATA%\RemoteFileManager\logs\app.log`；`--data-dir` 时写入 `<dir>\logs\app.log`。
- **格式**：`<RFC3339 UTC> [级别] [模块] 消息`，级别 `ERROR / WARN / INFO / DEBUG`；应用事件消息统一为原始结构化行 `event=<名称> key=value ...`（由 `raw_event()` 生成；值含空白、`=`、引号或反斜杠时用双引号包裹并转义），便于 grep 且无需为每条事件编写中文文案（如 `[ERROR] [connect] event=failed host=192.0.2.10:22 stage=connecting kind=connection_refused`）。错误事件只记录 `kind` / `stage` 等稳定字段；中文 `user_message()` 仅用于 Toast / 对话框，不写入日志。
- **级别**：`LogLevel` 顺序 `Error < Warn < Info < Debug`，文件与日志台均使用英文标记（`ERROR/WARN/INFO/DEBUG`），日志台按等级着色。
- **级别与开关**：默认记录 `INFO` 及以上应用事件与 `WARN`/`ERROR` 第三方库日志；设置 `RFM_LOG=debug` 后，`AppLog` 额外接收 `DEBUG` 应用事件，`log` 桥接器把 `russh` / `russh-sftp` 的级别上限提高到 `DEBUG`（含 `INFO`，不含 `TRACE`）。错误始终记录；`DEBUG` 过滤在 `AppLog::log` / `record` 内统一执行。
- **记录范围**：启动（版本）；连接生命周期（`connecting` / `connected` / `failed` / `disconnected`）；自动重连（`reconnect_started` / `reconnect_attempt` / `reconnect_failed` / `reconnect_wait` / `reconnected` / `reconnect_stopped`；唤醒探测 `wake_probe result=ok|failed`；看守拉起失败 `crash_guard_spawn_failed`）；主机指纹事件（`matched` / `unknown_prompt` / `trusted_saved` / `unknown_cancelled` / `changed_prompt` / `changed_accepted` / `changed_rejected` / `store_error` / `lookup_error`）；目录读取与文件操作（`op_failed`、`folder_created`、`file_created`、`renamed`、`delete_finished`）的成功与失败；配置损坏备份（`config_recovered file=... backup=...`）；传输任务生命周期（`transfer_queued` / `transfer_started` / `transfer_finished` / `transfer_failed` / `transfer_retry` / `transfer_resumed` / `transfer_source_changed` / `transfer_conflict` / `transfer_cancelled` / `transfer_waiting_reconnect` / `transfer_channel_opened` / `transfer_channel_failed` / `transfer_drop`，`transfer_child_started` 为 DEBUG）；panic 记录 `[ERROR] [panic] event=panic kind=unexpected_error location=... thread=... message=... backtrace=...`。
- **写入路径与来源边界**：
  - `AppLog::record(level, module, message)`：写文件并追加到日志台内存缓冲。用于应用层原始事件，由 SSH 引擎、SFTP 服务和 `AppShell` 在事件源头直接记录（UI 层不再拼中文日志）。
  - `AppLog::log(level, module, message)`：只写文件，不进入日志台。用于第三方库原始日志的 `log` crate 桥接器：仅接收 target 为 `russh` / `russh::*` / `russh_sftp` / `russh_sftp::*` 的记录，模块名使用 target，默认上限 `Warn`，`RFM_LOG=debug` 时上限 `Debug`；即使开启 debug 也不会挤占日志台的 500 条缓冲。
- **内存缓冲（日志台）**：`AppLog` 持有共享的 `LogBuffer`（`Arc<Mutex<VecDeque<LogEntry>>>`，容量 500，超出丢最旧；`seq` 单调递增）；`LogEntry { seq, time_secs, level, module, message }`。UI 每 25 ms 轮询按 `last_seen_seq` 增量取新条目到日志台状态；模块筛选（`connect`/`ssh`/`hostkey` 归「连接」、`fs` 归「文件」、`transfer` 归「传输」、其余归「应用」）与「仅错误/警告」只决定可见索引，复制把可见行按 `HH:MM:SS LEVEL message` 写入剪贴板并 Toast 计数；界面不提供清空按钮，筛选/复制不修改缓冲与 `app.log`。日志台为易失性会话视图，不读取历史文件、不持久化。`AppLog` 由 `AppServices` 创建后共享给所有标签的 SSH、SFTP 服务与 `AppShell`（日志台全局显示全部标签事件）；`AppServices::open` 安装一次性的 `log` 全局桥接器（不新增依赖包，`log = "=0.4.35"` 已在依赖树中）。
- **不记录**：密码、口令、令牌、私钥内容、文件内容；默认不记每次进度或每次点击，避免日志膨胀。
- **轮转**：写入前在进程内互斥锁下检查 `app.log` 大小，达到/超过 2 MiB 时删除 `app.log.3`，依次 `app.log.2 → .3`、`.1 → .2`、`app.log → .1`，随后新建追加；最多保留 3 份历史。改名/删除失败不 panic，继续追加当前文件；单文件追加与轮转由同一互斥锁串行化。阈值可由测试注入较小值。
- **降级**：写日志失败（磁盘满、无权限等）不得影响主流程，也不得导致 panic；行内换行符替换为空格，保证一条事件一行。
- **崩溃元数据与启动清理**：`logs/crash.json` 由 panic 钩子原子写入（`config::write_atomic`），看守进程读取匹配 `parent_pid` 的 `kind=panic` 记录后删除；`AppServices::open` 启动时删除不匹配当前进程或损坏的陈旧元数据；元数据只含版本、PID、类型、时间与日志路径，不含凭据。
- 与画板 14 的「打开日志文件夹」「复制错误信息」配合；已接入连接生命周期、自动重连、唤醒探测、主机指纹、SFTP 目录/文件操作、传输生命周期、第三方库桥接日志、轮转、panic 元数据与看守进程。

## 7. 依赖与许可

| 组件 | 版本 | 许可证 | 用途 |
|---|---|---|---|
| `gpui` | =0.3.0 | Apache-2.0 | 窗口/渲染/文本/输入 |
| `gpui-kit` | =1.1.0 | Apache-2.0 | 应用框架门面（含 gpui-base / gpui-component 等） |
| `russh` | =0.67.1 | Apache-2.0 | SSH 传输层（特性 `ring`、`flate2`、`key-rsa`、`key-ecdsa`、`key-encryption`；RSA 签名由 `rsa 0.10.0` 完成） |
| `russh-sftp` | =4.0.0 | Apache-2.0 | SFTP 客户端协议 |
| `tokio` | 1.55 | MIT | 异步运行时（`rt-multi-thread`、`macros`、`net`、`io-util`、`time`、`sync`） |
| `rfd` | =0.18.0 | MIT | 原生文件/文件夹对话框（`default-features = false`） |
| `keyring` | =4.2.0 | MIT OR Apache-2.0 | 凭据存储（Windows Credential Manager） |
| `serde` / `serde_json` | 1.0.230 / =1.0.157 | MIT OR Apache-2.0 | 配置序列化 |
| `uuid` | =1.30.0 | Apache-2.0 / MIT | 连接配置 ID（v4） |
| `time` | =0.3.55 | MIT OR Apache-2.0 | 本地时间显示（`local-offset`） |
| `log` | =0.4.35 | MIT OR Apache-2.0 | 第三方库（`russh` / `russh-sftp`）原始日志桥接；原已在依赖树中 |
| `windows` | 0.101（按需） | MIT OR Apache-2.0 | P1 OLE 拖出等原生能力，当前未引入 |

- 许可策略：仅允许 MIT / Apache-2.0 / BSD 类宽松许可；禁止引入 GPL/AGPL（除非单独决策）。
- 图标来源：通用界面图标由 GPUI Kit 内置的 Lucide 图标集提供（ISC，随 gpui-kit 依赖内嵌）；`src/icons/` 双色工具栏图标取自 Tabler Icons（MIT，5 个 20 px 工具栏图标）与 Bootstrap Icons（MIT，新建按钮与下拉菜单 16–18 px 图标），路径数据未改动，仅拆分颜色层，详见 `src/icons/README.md`。
- 安全审计：`cargo audit`（运维缓存可用 `--no-fetch`）当前 0 漏洞；存在 5 条来自 GPUI 依赖树的 unmaintained 提示（`paste`、`ttf-parser`、`zbus_names`、`zvariant`、`zvariant_derive`），已评估接受。
- `rsa 0.10.0` 已修复 RUSTSEC-2023-0071（计时侧信道），无需规避 `key-rsa` 特性。

## 8. 已验证的技术基线

以下为立项前技术验证的实测结论，作为性能与体积的基线参考：

| 主题 | 实测结果 |
|---|---|
| 体积与独立运行 | 单 exe 不依赖 Rust 运行时、同目录 0 DLL；`+crt-static` 消除 `VCRUNTIME140.dll` 依赖（+约 1% 体积）；系统基线 Windows 10 1903+ / Windows 11（`icuuc.dll`） |
| 当前 Release 构建 | `RFM.exe` 约 25.44 MiB（26,675,200 B，`strip = "symbols"` + `lto = "thin"` + `codegen-units = 1`），27 个导入全为系统 DLL，`check-exe.ps1` STANDALONE OK；全新构建约 7 分钟 |
| 虚拟表格（1 万行） | 每帧仅渲染约 14 行；打开 15–17 ms、排序 ≤4.5 ms、过滤 ≤1.4 ms、滚动中位 144 FPS；内存 58–62 MB WS（1k 与 10k 仅差约 1 MB） |
| 主题与中文 | RFM Light 浅色主题与设计 token；`Microsoft YaHei UI` + `Cascadia Mono` 中文显示；Input/Textarea 中文键入、粘贴与真实微软拼音 IME 组合输入正常；预置主题 + 字体探测把 `gpui_kit::init` 从 270–416 ms 降到 3.5–5.7 ms；热启动快档 0.17–0.25 s / 慢档 0.67–0.82 s（全新系统首次冷启动 1.27–2.49 s） |
| 原生对话框与拖入 | `rfd 0.18.0` 后台线程 + mpsc 回主线程；GPUI 0.3.0 原生 OLE `CF_HDROP` → `ExternalPaths`，真实资源管理器拖入/取消正常 |
| SSH/SFTP 认证 | 密码 + RSA/ECDSA/Ed25519（含口令）认证通过；known_hosts TOFU / 变更拒绝不覆盖；真实机密码认证不可测（`PasswordAuthentication no`），由进程内 russh 服务端覆盖 |
| 空闲保持与重连 | KeepAlive 10 s × max 2；空闲 16 分钟不断链；退避 0.5→1→2→5→10 s；短断线恢复后 0.45–1.78 s 重连成功，长断线最坏约 10.2 s；重连后恢复原目录 |
| 传输吞吐 | `RawSftpSession` pipeline 128 KiB × 8、在途上限 1 MiB；吞吐达同链路 `exec` 基线 76–128%（64/256 MiB）；取消 22–95 ms（双并发取消其一 228–384 ms）；`.rfmpart` 续传重传字节 = 剩余字节 100%；并发 2 聚合速度 ≈ 两任务之和 |

已知限制与待复测项：
- 传输吞吐在真实测试机上经用户自建加密组网测得，**有线千兆内网需复测**。
- 休眠唤醒通过 Windows 电源恢复通知（`PowerRegisterSuspendResumeNotification` 回调 → 全局 `watch`）触发 SFTP 3 s 超时 `canonicalize(".")` 探测；探测失败进入自动重连（非 Windows 平台为 no-op stub）。
- 独立 exe 尚未在真正全新、无任何开发工具的 Windows 系统上实测；"全新系统首次冷启动"为主要已知风险。

## 9. 正式工程配置

- 根 crate `rfm` 0.1.0，edition 2024，`rust-version = "1.100"`，`[[bin]] RFM`（分发物 `RFM.exe`）。
- `rust-toolchain.toml`：`channel = "1.100.1"`，`components = ["rustfmt", "clippy"]`。
- `.cargo/config.toml`：`[target.x86_64-pc-windows-msvc] rustflags = ["-C", "target-feature=+crt-static"]`。
- `[profile.release]`：`strip = "symbols"`、`lto = "thin"`、`codegen-units = 1`（保持默认 `opt-level = 3` 与 `panic = "unwind"`，不做激进压榨；单 exe ≤ 25 MiB）。
- 自动化/测试专用 CLI：`--data-dir <DIR>`（或 `RFM_DATA_DIR`）、`--memory-credentials`、`--automation-scenario <NAME>`（含 `reconnecting` / `reconnect-failed` / `startup-recovery` / `crash-error` / `new-menu` / `settings`）、`--exit-after-ms <MS>`；另有 `--version`、`--help`；内部看守模式 `--crash-guard <pid> [原始参数...]`（不出现在帮助与正常界面）。

## 10. 版本锁定与依赖策略

原则：**锁定 + 计划内更新 + 安全审计**，兼顾可复现构建与安全补丁。

1. **`Cargo.lock` 入库**，构建、测试、发布统一加 `--locked`：
   ```bash
   cargo build --release --locked
   cargo test --locked
   ```
2. **核心直接依赖用精确版本（`=`）**：`gpui`、`gpui-kit`、`russh`、`russh-sftp` 等；其余成熟库用 caret，实际版本由 `Cargo.lock` 锁定。用 `cargo tree -i gpui` 确认只有一份已测的 GPUI 版本。
3. **锁定 Rust 工具链**：`rust-toolchain.toml` 固定 1.100.1（原 1.94.0 无法编译 `gpui-macros 0.3.0`，其使用未稳定的 `str::trim_prefix_suffix`）。MSVC Build Tools 作为环境要求。
4. **禁止项**：不使用 `*` 版本、git 分支或本地路径依赖，只用 crates.io 发布版本；确需 patch 上游时 fork 并固定 commit 并在文档说明；不手动钉死间接依赖。
5. **更新流程**：仅在计划内（里程碑前）或安全公告时更新；先阅读上游 changelog；更新后执行 `cargo test --locked`、关键回归与体积/性能复测，再提交新的 `Cargo.lock`。
6. **安全与许可审计**：定期 `cargo audit`（每两周或每里程碑前至少一次；SSH/SFTP 或网络层公告立即评估）；新依赖核验许可证（MIT / Apache-2.0 / BSD 类）。

## 11. 开发与发布约定

### 构建与检查

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-exe.ps1 -Exe target/release/RFM.exe
cargo audit --no-fetch
```

- 环境：Windows 10 1903+ / Windows 11 x64、Rust 1.100.1（`rustup`，`rust-toolchain.toml` 自动选择）、MSVC 工具链与 VS Build Tools。
- CI（`.github/workflows/ci.yml`）：`windows-latest` 上执行 fmt、clippy（`-D warnings`）、test、release 构建、`check-exe.ps1` 独立 exe 门禁与 `cargo audit`。
- 发布物：`target/release/RFM.exe`（单文件，无需随带 `.pdb`）。
- 端到端脚本：`scripts/e2e-m1b.ps1`（PowerShell；使用 `--data-dir` 与 `--memory-credentials` 隔离，截图默认写入 `docs/screenshots/`，该目录被 `.gitignore` 忽略）。

### 安全与隐私

- 仓库、文档与设计稿中不写入真实主机地址、用户名、密码、密钥或令牌；示例统一使用 RFC 5737 文档专用地址 `192.0.2.x`。
- 日志与错误提示不包含密码、口令、令牌或私钥内容；凭据只通过 Windows 凭据管理器（或测试用内存实现）保存。
- 不读写用户 `~/.ssh/known_hosts`；应用自管 `%APPDATA%\RemoteFileManager\known_hosts`，指纹变化默认拒绝且不覆盖原记录。
- 依赖只使用宽松许可（MIT / Apache-2.0 / BSD 类）；参考开源实现（如 Arke，AGPL-3.0）时只借鉴思路，不复制代码、不引入 AGPL 依赖。
- 产品命名：显示名、窗口标题、`--version` 与可执行文件为 `RFM` / `RFM.exe`（Remote File Manager）；crate 名 `rfm`、数据目录与凭据服务名 `RemoteFileManager` 等内部标识保持不变。

## 12. 新增功能流程

加一个功能（或一个里程碑）按以下顺序走，保证不破坏架构边界：

1. **定行为**：在 `product.md` 写清用户故事与可验证的 AC；涉及界面/交互的更新 `ui-spec.md`，需要时先改 Penpot 设计稿并重新导出；非显而易见的取舍追加到 `design-notes.md`。
2. **定边界**：属于哪个模块；是否需要新的 `Command`/`Event`（或复用）；线程归属；是否需要 `request_id`；失败路径的 `kind()` / `user_message()` 与日志内容（确认不含凭据）。
3. **核心实现 + 单测**：核心逻辑不依赖 UI，可直接单测；连接/存储类用进程内测试服务端（参考 `ssh/test_server.rs`）或临时数据目录。
4. **接 UI**：状态变化写进 `ui/state.rs` 的折叠函数，`app.rs` 只做分发与渲染；业务逻辑不写进渲染函数。
5. **日志与错误**：新增失败路径都有中文提示和日志记录；必要时补 `RFM_LOG=debug` 细节。
6. **回归**：`fmt / clippy -D warnings / test / release build / check-exe / cargo audit`；涉及界面的补 e2e 脚本或截图核对（`scripts/e2e-*.ps1`）。
7. **更新文档**：`architecture.md` 模块表/约定；非显而易见的取舍写 `design-notes.md`；由用户决定是否提交。

示例（"打开目录"）：`ui` 发 `FsCommand::ListDir{request_id, path}` → `sftp/` 在 `rfm-ssh` 运行时经控制连接执行 `read_dir` → `FsEvent::Listed{request_id, path, entries}` → UI 状态折叠并渲染表格；M3 传输同理走 `transfer/` 的队列与事件。

### 界面与范围变更流程

- `docs/design/` 的 20 张导出图与 `docs/ui-spec.md` 为 P0 界面基线：界面调整须先修改 Penpot 设计稿并重新导出对应 PNG，再同步更新 `docs/ui-spec.md`；已定稿画板不得被随意改动，变更需在文档中说明原因。
- 产品范围或验收标准变更须同步修订 `docs/product.md`（及 `docs/ui-spec.md`、`docs/architecture.md` 如涉及），并在本地 `CLAUDE.md` 记录缘由。
