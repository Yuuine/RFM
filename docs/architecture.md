# RFM 架构说明

RFM（Remote File Manager）是精简的 Windows SSH/SFTP 客户端：单窗口多标签、单文件列表的 Explorer 风格，桌面工作区采用左侧导航 + 右侧内容双列布局，远程为主。优先级 **轻 > 低延迟 > 稳定**。

## 技术栈
- Rust 1.100.1（edition 2024）+ GPUI 0.3.0 + GPUI Kit 1.1.0（标题栏、组件与图标）
- `russh` + `russh-sftp`（tokio 单后台运行时）、`keyring`、`rfd`、`serde`/`serde_json`、`time`、`log`
- 新增 Rust 依赖时核对 MIT、Apache 或 BSD 许可。Release 构建使用 `+crt-static`、strip 和 thin LTO。

## 模块划分
- `src/main.rs`、`src/launch.rs`：入口、CLI、数据目录、自动化场景
- `src/app.rs`、`src/app/`：`src/app.rs` 保留 `AppShell` 组装、根渲染和 `Drop`；`src/app/` 的十二个领域为 `services.rs`、`window.rs`（含跨区域拖动）、`automation.rs`、`preferences.rs`、`profiles.rs`、`menu.rs`、`shortcuts.rs`、`events.rs`（协调前后台）、`connection.rs`（处理 SSH）、`lifecycle.rs`（统一关闭）、`update_guards.rs`（更新提示守卫）、`updates.rs`（更新调度、后台控制器与运行时）
- `src/config/`、`src/credentials.rs`：配置与凭据存储（`settings.rs` 含更新调度 `UpdateSchedule`）
- `src/ssh/`：连接、认证、主机指纹、KeepAlive、自动重连、电源/唤醒探测、exec 命令流、复用现有连接的 PTY 控制台通道
- `src/console/`：`mod.rs` 处理隐藏入口 `--console-host`，`bridge.rs` 启动辅助进程并建立命名管道，`protocol.rs` 定义帧协议，`host.rs` 负责 Windows 控制台输入输出，`encoding.rs` 处理流式字符转换。路径栏命令识别、补全和标题处理归 `src/ui/remote/console_command.rs`。
- `src/sftp/`：远程目录/文件操作与递归搜索（GNU find exec 优先、SFTP BFS 回退、节流快照与取消）
- `src/transfer/`：每标签传输队列、上传下载管道、断点续传、冲突/重试/速度
- `src/update/`：应用更新核心——`manifest.rs`（`latest.json` 解析校验与版本比较）、`http.rs`（`Fetcher`/`WinHttpFetcher`）、`download.rs`（`.part` 流式下载与大小/SHA-256 校验）、`install.rs`（安装/绿色版识别与提权启动安装器）、`schedule.rs`（每日/退避/跳过/推迟策略）、`service.rs`（`UpdateState`/`UpdateEvent`）
- `src/logging.rs`、`src/crash_guard.rs`：日志轮转、崩溃看守与错误页
- `src/ui/`：GPUI 视图与交互层，按职责分目录，各目录统一以 `mod.rs` 为入口：
  - `shell/`：`state.rs` 仅保留 `Screen`、`RemoteSession`、`PendingRemote`；`notifications.rs` 管理 `ToastKind`、`ToastItem`、`ToastQueue` 与提示时长常量；`time.rs` 提供 `local_offset_secs`、`parse_rfc3339_utc` 与本地时间格式化辅助；`tabs.rs` 负责多标签与标签排序/生命周期；`shortcuts.rs` 处理标签快捷键与拦截条件；`titlebar.rs` 负责标题栏、标签条与 `TAB_BAR_HEIGHT`
  - `connection/`：`home.rs`（连接首页）、`dialog.rs`（新建/编辑连接）、`hostkey.rs`（主机指纹）、`state.rs`（`ConnectionUi`、`ConnectSource`、重连与连接流程状态）
  - `remote/`：远程工作区及其子模块
  - `activity/`：`status_bar.rs`（全局状态栏）、`drawer.rs`（底部抽屉布局、状态与 `DRAWER_BOTTOM_GAP`/`DRAWER_HEADER_HEIGHT` 常量）、`logs.rs`（日志页及 `activity::LogConsoleState`）、`transfer.rs`（传输页）
  - `settings/`：设置页、`font_picker.rs`、`update.rs`（关于与更新卡片）、`whats_new.rs`
  - `system/`：`crash.rs`、`recovery.rs`（崩溃与恢复页）
  - `overlays/`：`toast.rs` 通知展示、`menu.rs` 菜单渲染/定位与 `menu::click_position`、`confirm.rs` 删除与关闭确认逻辑、`update_prompt.rs` 更新右下提示/居中详情与键盘
  - `style/`：`palette.rs`、`font_scale.rs`（主题 token 与字号缩放）
- `src/ui/components/`：唯一的统一共享控件层，统一经 `components/mod.rs` 导出按钮（`btn`/`icon_btn`）、开关、复选框（`checkbox`）、单选框（`radio`）、状态点（`dot`）、分段控件、卡片、弹窗、图标底块（`icon_tile`）、徽标与 `spinner` 等
- `src/ui/remote/mod.rs`：远程工作区壳、会话协调与事件分发；子模块：
  - 数据与搜索：`files.rs` 纯浏览器状态及列表/排序/面包屑/格式化；`state.rs` `RemoteUi`、`RemoteDeleteConfirm` 等交互状态；`search.rs` 搜索状态与匹配辅助；`search_control.rs` 搜索/过滤控件与递归扫描生命周期
  - 导航与操作：`navigation.rs` 右列导航条与路径/星标/控制台/搜索控件渲染；`path.rs` 路径编辑、目录导航与控制台打开；`toolbar.rs` 工具栏按钮与操作入口；`toolbar_menu.rs` 下拉行模型、键盘导航与菜单/触发器定位；`actions.rs` 上传/下载、删除确认、复制路径、隐藏/排序切换与列宽持久化；`inline_edit.rs` 新建下拉与行内新建/重命名；`selection.rs` 选择、行激活、定位与菜单请求；`shortcuts.rs` 远程快捷键、Esc 优先级、焦点与弹层拦截
  - 列表与侧栏：`sidebar.rs` 左栏连接胶囊、远程位置与快捷访问；`list.rs` 目录/搜索结果列表容器及加载/空/错误/截断状态；`file_table.rs` 文件与搜索结果行/列头/行内编辑；`scroll.rs` 滚动、行密度映射与 overlay 滚动条；`details.rs` 可调详情栏；`clipboard.rs` 剪贴板粘贴上传；`console_command.rs` 路径栏命令识别、补全与标题处理
- `src/theme.rs`、`themes/rfm-light.json`、`themes/rfm-visual.json`、`src/ui/style/palette.rs`、`src/ui/style/font_scale.rs`：RFM Light 主题、字体注入、视觉参数与颜色/尺寸/字号 token
- `src/assets.rs`、`src/icons/`、`src/ui/icons/mod.rs`、`src/ui/icons/file.rs`：可视化资源——业务统一图标入口为 `crate::ui::icons`（`src/ui/icons/mod.rs`：`UiIcon`、`IconSlot`、`icon`、`entry_icon`、`app_logo`），静态 24 px 线性 SVG 与三层应用图标数据位于顶层 `src/icons/web.rs`、`src/icons/app.rs`，文件/文件夹多色图层及 `entry_type_label` 由 `src/ui/icons/file.rs` 提供并仅在 `ui::icons` 内部委托使用；`src/assets.rs` 的 `AppAssets` 仅转发 GPUI Kit 默认组件资源（框架控件与 spinner 保持内置图标），只有 `assets/app-icon.ico` 经 `assets/app-icon.rc` 与 `build.rs` 嵌入可执行文件，`assets/app-icon.svg` 供原型和 `src/icons/app.rs` 分层来源使用
- `playground/`：独立 Vue 3 + TypeScript + Vite 单页交互原型，复用主题与图标，仅用内存示例数据模拟，不参与客户端构建

## 线程与通信
- UI 线程负责渲染与状态折叠，不阻塞网络 I/O。
- 后台 `rfm-ssh` 线程（单 tokio 运行时）：每标签一个 `SshService`、`FsService`、`TransferService` worker。
- UI → 后台使用命令，后台 → UI 使用事件；UI 每 25 ms 轮询 drain，请求带 `request_id` 防竞态。
- 传输使用独立 SFTP 通道，断线重连后按 `.rfmpart` 续传。
- 递归搜索在后台扫描并节流回传排序后的 top-K 快照与累计进度；切换目录、刷新、清空查询或断连时取消。
- `SshService` 在终端打开请求入队前为所属标签计数，计数随请求移交给终端任务。发送失败、请求被丢弃或任务结束时自动释放。
- 每个已认证的 SSH 会话独立通知其所有终端退出。主动断开、替换连接或关闭标签时取消，意外断线及唤醒探测失败时尽可能在终端显示断线提示。重连会创建新会话，旧终端不会迁移。
- `ssh/console.rs` 在后台独立转发 PTY 输入和输出，任一方向等待写入时仍可响应会话结束。UI 只接收打开失败事件，终端字节流直接经命名管道送达辅助进程。

## 应用更新
- 调度与开关：`src/app/updates.rs` 负责后台检查/下载与提示运行时，`src/update/schedule.rs` 负责调度；`settings.json` 持久化自动检查开关（默认开启）、上次成功时间及失败/跳过/推迟记录。自动检查仅正常正式启动启用（调试、自动化、隔离及崩溃恢复运行禁用），启动后 30 秒首次评估，成功后（含已发现可用版本）每 24 小时复查，失败按 1/6/24 小时退避；关闭开关停止调度并清除提示，手动检查不受开关、间隔或跳过/推迟限制。
- 手动覆盖与提示：手动检查复用进行中的检查、不抢占下载/校验或待安装流程，发现新版本直接打开详情。自动发现只发非抢焦点右下提示；窗口失焦、输入编辑、拖拽、菜单、Toast 或更高优先级弹层时延后；详情打开时接管键盘（Tab/Shift+Tab 循环当前全部动作，Enter/Space 执行）并拦截背景快捷键与拖入上传。
- 跳过与推迟：跳过仅抑制该版本的自动提示/徽标，推迟（明天提醒）24 小时内不再提示该版本，均不停止自动检查且不影响新版本；关闭可用版本详情同样写入 24 小时推迟，下载/校验期间隐藏详情不中断后台任务。
- 自动检查只获取更新清单。安装版在用户确认后下载安装包，由客户端校验文件大小与 SHA-256。安装包保存在 `%TEMP%\<应用目录>\updates`，不受 `--data-dir` 影响。用户选择安装并通过关闭确认后，客户端启动安装器、记录新功能并退出。绿色版的更新入口打开 GitHub Releases 页面，由用户手动下载和替换。

## 界面要点
- 窗口与主题：单窗口默认 1120×720，最小 1040×640；嵌入 `themes/rfm-light.json`（RFM Light，`src/theme.rs` 注入字体，`src/ui/style/palette.rs` 提供颜色与尺寸 token）。42 px 标题栏左列产品图标/RFM/设置，右列标签/加号/窗控，活动标签外弧连接白色工作区；左栏 196 px（≤1080 px 为 177 px，`ui::style::palette::nav_width`）`#F5F8FC`、右列白底；导航 56 px、工具栏 52 px、状态栏 32 px（`#F8FAFD`）；文件行高随列表密度为紧凑 30 / 标准 35 / 宽松 42 px（默认标准 35），文件与搜索结果选中行浅蓝底 `#DCEAFF`（悬停 `#D5E6FF`）+ 1 px `#8BB8F4` 描边，其余浅蓝强调/导航选中底使用 `#E3F0FD`。
- 行高与密度：共享视觉参数 `themes/rfm-visual.json` 定义列表密度行高 `row_heights`（紧凑 30 / 标准 35 / 宽松 42 px，默认标准 35）、文件图标 20 px、文件图标间距 10 px 以及正文/辅助字号 14/13 px（`font_px(14.)`/`font_px(13.)` 对应 Web 字号）；设置行 60–64 px、卡片圆角 14 px、行图标 34 px 浅灰蓝底；分段控件高 30 px（浅灰蓝轨道 + 白色弹性滑块），开关 40×22 px；传输表头 32 px、任务行 46 px，日志行 26 px 并使用 12 px 等宽字体与 18 px 行高；大字号下日志/状态栏控件随字号自适应并在 1040 px 最小窗口保持不溢出。
- 双列与导航：远程页左栏为连接状态胶囊、远程位置与快捷访问固定项；右列依次为导航区、工具栏、文件区。导航区含后退/前进/上级/刷新、面包屑/路径输入、固定星标、独立「控制台」按钮和搜索框（宽 210–250 px、约 24%，紧凑布局 210 px）；路径过长按完整层级省略，点击展开被省略路径（沿用目录图标），输入框失焦恢复当前路径；星标在已连接且路径有效时切换 `pinned_paths`；控制台按钮与路径栏 `cmd`/`powershell` 共用“已连接且未重连”校验，复用当前标签 SSH 连接在当前远程目录打开系统终端（Windows Terminal / conhost），不在应用内渲染终端；编辑路径时补全候选栏跟随路径栏（Tab/点击补全、Enter 执行候选、Esc 先收起再退出）。首页、设置、连接对话框与主机指纹页沿用同一主题和面板/按钮规格。
- 详情栏：远程页右列文件区右侧的详情栏可调宽，默认 242 px，可调范围 220–480 px，窗口足够时至少给列表保留 540 px；左边缘 1 px 分隔线位于 7 px 热区内，向左拖变宽、向右拖变窄，双击分隔线恢复默认宽度。工具栏最右侧的「详细信息」按钮切换详情栏显示，双击文件或按 `Enter` 打开选中文件会展开详情栏。单选时显示类型、修改时间、权限（受“显示权限列”与 `rwx`/数字格式控制）、路径和符号链接目标，文件显示大小而目录不显示大小。`Esc` 依次处理路径编辑、行内编辑与搜索框，然后关闭详情栏，最后清除选择。宽度由所有标签共享并持久化到 `settings.json` 的 `details_width`，窄窗口仅临时压缩显示宽度而不覆盖已保存偏好；拖动中改变窗口大小会取消本次拖动，避免写入由视口夹取产生的宽度。
- 工具栏与视图：新建▾（文件夹/文件）、上传▾（上传文件/文件夹/粘贴上传）、粘贴、下载、重命名、复制路径、删除，右侧为隐藏文件切换、视图▾（列表密度 紧凑/标准/宽松、显示隐藏文件、显示权限列）与最右侧的详细信息切换按钮；上传/视图下拉支持 Up/Down/Enter 选择并跟随触发按钮定位；上传经 `rfd` 后台对话框与 `TransferService`，支持拖入上传。
- 文件区、标签与拖拽：文件行高随列表密度（紧凑 30 / 标准 35 / 宽松 42 px，默认标准 35）、Windows 自然排序、列宽持久化、行内重命名/新建、删除确认与失败汇总、overlay 滚动条；文件与分类/特殊目录使用多色图标；快捷访问固定项复用文件区图标。未选中标签带浅色底与边框；标签页与快捷访问固定项可拖动排序，按槽位中线越界交换、每帧最多一次，拖动期间仅内存排序并隐藏原项，松手保存、取消恢复；标签顺序随标签页持久化，最多 12 个标签在 1040 px 宽下仍全部可达。
- 搜索：默认当前目录过滤并高亮，可选包含子文件夹；`Ctrl+F` 聚焦，`Esc` 清理；递归扫描结果四列并支持双击定位高亮。
- 底栏与抽屉：全局 32 px 状态栏（递归扫描状态居中胶囊）；远程左侧为与左栏对齐的连接/SFTP 状态轨（按真实状态显示 已连接/SFTP 就绪、重连中/SFTP 不可用、正在断开），其余显示文件摘要与搜索反馈；右侧为活动传输摘要与常显「传输」「日志」按钮，点当前页收起、点另一页切换。打开时抽屉浮动于状态栏上方，独立头部包含带图标的共享分段开关（传输/日志，白色弹性滑块）、当前页操作（传输页「全部清除」；日志页模块筛选/仅错误警告/复制）与关闭，支持拖高度并独占滚轮/交互；日志保留最近 500 条，行内时间/级别/消息按等宽列对齐。Ctrl+J 在远程页、重连页以及非远程的连接首页/设置页共用同一抽屉切换：日志页切到传输页，再按收起；输入框、菜单、模态对话框、字体选择、关闭保护、传输冲突或行内编辑打开时不抢键，Esc 仍由层级关闭优先处理。
- 状态来源：连接/重连/SFTP 状态、传输摘要、凭据认证、主机指纹、文件操作、搜索和远程控制台均使用当前会话与后端服务。
- 关闭确认包含正在打开的终端。关闭标签页（X / 中键 / Ctrl+W）只检查目标标签，关闭窗口（标题栏 X / Alt+F4）检查所有标签。断开连接还检查目标标签的未完成传输，安装更新同时检查全部标签的终端与未完成传输。弹窗默认聚焦「取消」，Esc 取消。
- 设置：独立标签页（常规 / 外观 / 数据与日志 / 关于与更新），左栏贴合导航宽度 `nav_width`、右列白底与内容滚动分区；支持字体、权限列、窗口/标签持久化与「关于与更新」，行图标统一浅灰蓝底、分组卡片与分段控件沿用统一组件规格。

## 数据与配置
- 配置目录 `%APPDATA%\RemoteFileManager\`：`profiles.json`、`settings.json`、`known_hosts`（原子写、损坏备份）；`settings.json` 保存窗口、标签、字体、列宽及详情栏宽度 `details_width` 等偏好；debug 使用 `-dev` 隔离目录。`--data-dir`/`RFM_DATA_DIR` 把 `profiles.json`、`settings.json`（均含损坏备份）、`known_hosts` 与 `logs/`（含 `app.log`、`crash.json`）重定向到指定目录，不改变凭据存储与更新下载临时目录。
- 凭据存 Windows 凭据管理器（正式版服务名 `RemoteFileManager`，debug 为 `RemoteFileManager-dev`）。`--memory-credentials` 改用内存实现，`--data-dir` 不影响凭据存储。
- 日志 `%LOCALAPPDATA%\RemoteFileManager\logs\app.log`：轮转、panic 记录与看守错误页；远程 exec 命令记录在日志台「命令」模块。

## 发布与验证
- 版本唯一来源 `Cargo.toml`；release-plz 管理版本 PR/tag/draft Release；`scripts/package-release.ps1` 生成 `dist/RFM.exe` 与 `dist/RFM-Setup.exe`（Inno Setup）。
- CLI：`--data-dir`、`--memory-credentials`、`--automation-scenario`、`--exit-after-ms`、`--version`、`--help`；自动化场景覆盖连接、远程、抽屉、关闭保护等状态，并提供 `remote-fixtures` 隔离夹具（长路径、符号链接、详情面板与侧栏活动任务）。
- 验证：`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked`、`cargo build --release --locked`、`scripts/check-exe.ps1`、`scripts/e2e-modules.ps1`、`cargo audit`（CI，联网更新 advisory 数据库）或 `cargo audit --no-fetch`（离线使用本地缓存）。
- 界面设计以 Penpot 设计稿为准，仓库不维护设计文档与导出图。
